//! Single-user local demo. Run from the Rust workspace or alongside dist/.
mod control;
mod restore;
use pf_server::{AppState, config::Config, initialize, router};
use rand::{Rng, distributions::Alphanumeric, rngs::OsRng};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions, PgSslMode};
use std::{
    env,
    error::Error,
    fs,
    io::Write,
    net::SocketAddr,
    path::{Path, PathBuf},
    process::Command,
};

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;

fn port(key: &str, default: u16) -> Result<u16> {
    let value = env::var(key)
        .unwrap_or_else(|_| default.to_string())
        .parse::<std::num::NonZeroU16>()?;
    Ok(value.get())
}
fn secret(path: &Path) -> Result<String> {
    if !path.try_exists()? {
        let mut options = fs::OpenOptions::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let value: String = OsRng
            .sample_iter(Alphanumeric)
            .take(48)
            .map(char::from)
            .collect();
        options
            .write(true)
            .create_new(true)
            .open(path)?
            .write_all(value.as_bytes())?;
    }
    let value = fs::read_to_string(path)?;
    if value.len() != 48 || !value.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(format!("Invalid local secret file {}", path.display()).into());
    }
    Ok(value)
}

fn checked_alias(runtime: &Path, value: &str) -> Result<PathBuf> {
    let path = Path::new(value.trim_start_matches('\u{feff}').trim());
    if !path.is_absolute() || !path.is_dir() || path.canonicalize()? != runtime.canonicalize()? {
        return Err("postgres-root.txt must point to this project's .runtime directory".into());
    }
    // Keep the ASCII junction spelling for PostgreSQL, not its Unicode target.
    Ok(path.to_owned())
}

fn runtime_dir() -> Result<PathBuf> {
    let runtime = Path::new("../.runtime");
    let alias = runtime.join("postgres-root.txt");
    if cfg!(windows) && alias.try_exists()? {
        return checked_alias(runtime, &fs::read_to_string(alias)?);
    }
    Ok(runtime.to_owned())
}

fn postgres_bin() -> Result<PathBuf> {
    if let Some(bin) = env::var_os("PF_PG_BIN") {
        return Ok(bin.into());
    }
    let bundled = runtime_dir()?.join("pgsql/bin");
    Ok(if bundled.is_dir() {
        bundled
    } else {
        PathBuf::new()
    })
}

struct Cluster {
    bin: PathBuf,
    data: PathBuf,
    started: bool,
}
impl Cluster {
    fn command(&self, name: &str) -> Command {
        let mut cmd = Command::new(self.bin.join(format!("{name}{}", env::consts::EXE_SUFFIX)));
        // macOS locale discovery can spawn threads before PostgreSQL forks.
        #[cfg(target_os = "macos")]
        cmd.env("LC_ALL", "C");
        // Ctrl+C belongs to the launcher. In particular, do not interrupt
        // pg_ctl between spawning postgres and confirming successful startup.
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x00000200); // CREATE_NEW_PROCESS_GROUP
        }
        cmd.arg("-D").arg(&self.data);
        cmd
    }
    fn local(root: &Path) -> Result<Self> {
        Ok(Self {
            bin: postgres_bin()?,
            data: root.join("pgdata"),
            started: false,
        })
    }
    fn confirm_stopped(root: &Path) -> Result {
        if !root.join("pgdata/postmaster.pid").try_exists()? {
            return Ok(());
        }
        // A leftover PID file can be stale. Only pg_ctl status 3 confirms
        // no server; a separate invocation never owns this cluster.
        let status = Self::local(root)
            .and_then(|cluster| Ok(cluster.command("pg_ctl").arg("status").output()?.status));
        let reason = match status {
            Ok(s) if s.code() == Some(3) => return Ok(()),
            Ok(s) if s.success() => "PostgreSQL is still running".to_string(),
            Ok(s) => format!("PostgreSQL shutdown unconfirmed ({s})"),
            Err(e) => format!("PostgreSQL shutdown unconfirmed (check PF_PG_BIN: {e})"),
        };
        Err(format!(
            "{reason}. Check pg_ctl -D \"{}\" status. Only if this is your local launcher cluster, use pg_ctl -D \"{}\" -m fast -w stop before restarting.",
            root.join("pgdata").display(), root.join("pgdata").display()
        ).into())
    }
    fn start(root: &Path, db_port: u16, password: &Path) -> Result<Self> {
        let mut cluster = Self::local(root)?;
        if !cluster.data.join("PG_VERSION").is_file()
            && !cluster
                .command("initdb")
                .args([
                    "-U",
                    "postgres",
                    "--auth=scram-sha-256",
                    "--encoding=UTF8",
                    "--locale=C",
                    "--pwfile",
                ])
                .arg(password)
                .status()?
                .success()
        {
            return Err("initdb failed".into());
        }
        let log = root.join("postgres.log");
        if !cluster
            .command("pg_ctl")
            .arg("-l")
            .arg(&log)
            .arg("-o")
            .arg(format!(
                "-h 127.0.0.1 -p {db_port} -c unix_socket_directories="
            ))
            .args(["-w", "start"])
            .status()?
            .success()
        {
            return Err(format!("PostgreSQL startup failed. See {}", log.display()).into());
        }
        cluster.started = true;
        Ok(cluster)
    }
}
impl Cluster {
    fn stop(&mut self) -> Result {
        if !self.started {
            return Ok(());
        }
        if !self
            .command("pg_ctl")
            .args(["-m", "fast", "-w", "stop"])
            .status()
            .is_ok_and(|s| s.success())
        {
            return Err(format!("Check PostgreSQL status for {}", self.data.display()).into());
        }
        self.started = false;
        Ok(())
    }
}
impl Drop for Cluster {
    fn drop(&mut self) {
        if let Err(error) = self.stop() {
            eprintln!("{error}");
        }
    }
}

#[tokio::main]
async fn main() -> Result {
    let explicit = env::var_os("PF_RUST_DATA").map(PathBuf::from);
    let root = match &explicit {
        Some(path) => path.clone(),
        None => runtime_dir()?.join("rust-local"),
    };
    let mut args = env::args_os().skip(1);
    if let Some(arg) = args.next() {
        if arg == "--stop" && args.next().is_none() {
            return control::stop(&root);
        }
        if arg == "--restore"
            && let Some(file) = args.next()
            && args.next().is_none()
        {
            let destination = explicit.ok_or("Set PF_RUST_DATA explicitly for --restore")?;
            return restore::restore(&destination, Path::new(&file)).await;
        }
        return Err("Usage: pf-launcher [--stop | --restore <trusted-pg_dump-Fc>]".into());
    }
    let web = env::var_os("PF_WEB_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            let dir = env::current_exe().ok()?.parent()?.join("dist");
            dir.join("index.html").is_file().then_some(dir)
        })
        .unwrap_or_else(|| PathBuf::from("dist"));
    if !web.join("index.html").is_file() {
        return Err(format!(
            "Missing {}/index.html. Run pf-build or set PF_WEB_DIR.",
            web.display()
        )
        .into());
    }
    let http = port("PF_RUST_PORT", 3001)?;
    let pg = port("PF_RUST_PG_PORT", 55441)?;
    let _lock = control::acquire(&root)?;
    restore::check_ready(&root)?;
    Cluster::confirm_stopped(&root)?;
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", http)).await?;
    let probe = std::net::TcpListener::bind(("127.0.0.1", pg))?;
    let admin_path = root.join("admin.key");
    if root.join("pgdata/PG_VERSION").exists()
        && ["admin.key", "app.key", "jwt.key"]
            .iter()
            .any(|name| !root.join(name).is_file())
    {
        return Err("Existing cluster without local keys. Check PF_RUST_DATA.".into());
    }
    let admin = secret(&admin_path)?;
    let password = secret(&root.join("app.key"))?;
    let mut config = Config::from_lookup(|k| {
        if k == "DEMO_SEED_PASSWORD" {
            env::var(k).ok()
        } else {
            None
        }
    })?;
    config.jwt_secret = secret(&root.join("jwt.key"))?;
    config.refresh_cookie = "pf_local_refresh_token".into();
    config.cors_origins = vec![
        format!("http://127.0.0.1:{http}"),
        format!("http://localhost:{http}"),
    ];
    config.web_dir = Some(web.to_str().ok_or("Invalid web path")?.into());
    let shutdown = tokio::spawn(tokio::signal::ctrl_c());
    tokio::task::yield_now().await;
    drop(probe);
    let _cluster = Cluster::start(&root, pg, &admin_path)?;
    let pool = connect_local(pg, &admin, &password, config.pool_size).await?;
    initialize(&pool, &config).await.map_err(|e| e.detail)?;
    let app = router(AppState::new(pool.clone(), config));
    if http == 3000 {
        println!("Recommended for existing browser data: http://localhost:3000/");
    }
    println!("http://127.0.0.1:{http}/  (Ctrl+C to stop)");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        tokio::select! {
            _ = shutdown => (),
            _ = control::requested(&root) => (),
        }
    })
    .await?;
    pool.close().await;
    Ok(())
}

async fn connect_local(
    pg: u16,
    admin: &str,
    password: &str,
    pool_size: u32,
) -> Result<sqlx::PgPool> {
    let options = PgConnectOptions::new_without_pgpass()
        .host("127.0.0.1")
        .hostaddr(std::net::Ipv4Addr::LOCALHOST)
        .ssl_mode(PgSslMode::Disable)
        .port(pg)
        .database("postgres");
    let setup = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options.clone().username("postgres").password(admin))
        .await?;
    if !sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT FROM pg_roles WHERE rolname='pf_local')",
    )
    .fetch_one(&setup)
    .await?
    {
        // password is strictly alphanumeric, generated and validated above.
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "CREATE ROLE pf_local LOGIN PASSWORD '{password}';
             GRANT USAGE, CREATE ON SCHEMA public TO pf_local;"
        )))
        .execute(&setup)
        .await?;
    }
    setup.close().await;
    let pool = PgPoolOptions::new()
        .max_connections(pool_size)
        .connect_with(options.username("pf_local").password(password))
        .await?;
    Ok(pool)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_alias_must_resolve_to_this_runtime_and_keep_its_spelling() {
        let runtime = Path::new(env!("CARGO_MANIFEST_DIR"));
        let alias = runtime.join("src").join("..");
        let value = format!("\u{feff}{}\r\n", alias.display());
        assert_eq!(checked_alias(runtime, &value).unwrap(), alias);
        assert!(checked_alias(runtime, "..").is_err());
        assert!(checked_alias(runtime, runtime.parent().unwrap().to_str().unwrap()).is_err());
    }
}

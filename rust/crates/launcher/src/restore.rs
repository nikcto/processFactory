use super::{Cluster, Config, Result, connect_local, control, port, secret};
use std::{
    env, fs,
    io::Read,
    net::TcpListener,
    path::Path,
    process::{Command, Stdio},
};

const CANCELLED: &str = "Restore cancelled. No data published; retry in a new PF_RUST_DATA.";

// Constructing the stream synchronously installs the handler before initdb.
#[cfg(unix)]
fn interrupts() -> std::io::Result<tokio::signal::unix::Signal> {
    use tokio::signal::unix::{SignalKind, signal};
    signal(SignalKind::interrupt())
}
#[cfg(windows)]
fn interrupts() -> std::io::Result<tokio::signal::windows::CtrlC> {
    tokio::signal::windows::ctrl_c()
}

const PENDING: &str = "restore.pending";

pub(super) fn check_ready(root: &Path) -> Result {
    if root.join(PENDING).try_exists()? {
        return Err("Incomplete restore. Check restore.pending/pgdata and retry in a NEW PF_RUST_DATA directory.".into());
    }
    Ok(())
}

pub(super) async fn restore(root: &Path, archive: &Path) -> Result {
    if !root.is_absolute() {
        return Err("Set PF_RUST_DATA to a new absolute path for --restore".into());
    }
    let mut interrupt = interrupts()?;
    let mut dir = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        dir.mode(0o700);
    }
    dir.create(root)
        .map_err(|e| format!("Restore requires a NEW PF_RUST_DATA with an existing parent: {e}"))?;
    let _lock = control::acquire(root)?;
    for entry in fs::read_dir(root)? {
        let name = entry?.file_name();
        if name != "launcher.control" && name != "launcher.lock" {
            return Err("PF_RUST_DATA was claimed by another process".into());
        }
    }
    // The directory itself gates normal startup across errors and power loss.
    let stage = root.join(PENDING);
    fs::create_dir(&stage)?;
    if !archive.symlink_metadata()?.is_file() {
        return Err("Expected a regular file from pg_dump -Fc".into());
    }
    let mut magic = [0; 5];
    fs::File::open(archive)?.read_exact(&mut magic)?;
    if &magic != b"PGDMP" {
        return Err("Expected pg_dump -Fc".into());
    }
    let pg = port("PF_RUST_PG_PORT", 55441)?;
    let probe = TcpListener::bind(("127.0.0.1", pg))?;
    let admin_path = stage.join("admin.key");
    let admin = secret(&admin_path)?;
    let password = secret(&stage.join("app.key"))?;
    secret(&stage.join("jwt.key"))?;
    tokio::select! {
        biased;
        _ = interrupt.recv() => return Err(CANCELLED.into()),
        _ = tokio::task::yield_now() => (),
    }
    drop(probe);
    let mut cluster = Cluster::start(&stage, pg, &admin_path)?;
    let pool = tokio::select! {
        biased;
        _ = interrupt.recv() => return Err(CANCELLED.into()),
        pool = connect_local(pg, &admin, &password, 1) => pool.map_err(|_| "Cannot prepare local restore role")?,
    };
    let result = import(&cluster, pg, &password, archive, &pool, interrupt.recv()).await;
    pool.close().await;
    cluster.stop()?;
    tokio::select! {
        biased;
        _ = interrupt.recv() => return Err(CANCELLED.into()),
        _ = tokio::task::yield_now() => result?,
    }
    for name in ["admin.key", "app.key", "jwt.key", "postgres.log", "pgdata"] {
        fs::rename(stage.join(name), root.join(name))?;
    }
    fs::remove_dir(stage)?;
    println!("Restore verified. Start pf-launcher with the same PF_RUST_DATA.");
    Ok(())
}

async fn import(
    cluster: &Cluster,
    pg: u16,
    password: &str,
    archive: &Path,
    pool: &sqlx::PgPool,
    cancelled: impl Future<Output = Option<()>>,
) -> Result {
    let command = || {
        let mut restore = Command::new(
            cluster
                .bin
                .join(format!("pg_restore{}", env::consts::EXE_SUFFIX)),
        );
        for (key, _) in env::vars_os() {
            if key.to_string_lossy().to_ascii_uppercase().starts_with("PG") {
                restore.env_remove(key);
            }
        }
        restore.env("LC_ALL", "C");
        restore
    };
    let path = std::path::absolute(archive)?;
    let list = command()
        .args(["--format=custom", "--list"])
        .arg(&path)
        .output()?;
    let toc = String::from_utf8_lossy(&list.stdout);
    for table in [
        "alembic_version",
        "teams",
        "users",
        "invites",
        "refresh_tokens",
        "projects",
        "project_sheets",
        "shift_runs",
        "loss_cases",
        "acceptance_checks",
        "seed_history",
    ] {
        let entry = format!(" TABLE DATA public {table} ");
        if !list.status.success() || !toc.lines().any(|line| line.contains(&entry)) {
            return Err(format!(
                "Missing {table} data section; use a full pg_dump -Fc of ProcessFactory 0002"
            )
            .into());
        }
    }
    tokio::pin!(cancelled);
    tokio::select! {
        biased;
        _ = &mut cancelled => return Err(CANCELLED.into()),
        _ = tokio::task::yield_now() => (),
    }
    let mut child = tokio::process::Command::from(command())
        .args([
            "--format=custom",
            "--single-transaction",
            "--no-owner",
            "--no-acl",
            "--no-tablespaces",
            "--no-password",
            "-h",
            "127.0.0.1",
            "-p",
            &pg.to_string(),
            "-U",
            "pf_local",
            "-d",
            "postgres",
        ])
        .arg(path)
        .env("PGPASSWORD", password)
        .env("PGSSLMODE", "disable")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let status = tokio::select! {
        biased;
        _ = cancelled => {
            // Only this child handle belongs to us. Reap even if the terminal
            // already delivered Ctrl+C directly to pg_restore.
            let _ = child.start_kill();
            child.wait().await?;
            return Err(CANCELLED.into());
        }
        status = child.wait() => status?,
    };
    if !status.success() {
        return Err(format!(
            "pg_restore failed ({status}); check the full dump, roles and PostgreSQL versions"
        )
        .into());
    }
    let versions: Vec<String> =
        sqlx::query_scalar("SELECT version_num FROM public.alembic_version LIMIT 2")
            .fetch_all(pool)
            .await
            .map_err(|_| "Missing Alembic marker")?;
    if versions != ["0002"] {
        return Err("Expected Alembic 0002".into());
    }
    let config = Config::from_lookup(|_| None)?;
    pf_server::migrations::migrate(pool, config.advisory_lock)
        .await
        .map_err(|_| "Restored schema failed ProcessFactory validation")?;
    Ok(())
}

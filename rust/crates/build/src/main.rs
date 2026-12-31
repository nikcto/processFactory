//! Portable build entry point for the browser. No Node, Python or Trunk needed.
use sha2::{Digest, Sha256};
use std::{
    env,
    error::Error,
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

#[cfg(target_os = "macos")]
mod macos;

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;
const SW: &str = include_str!("../assets/sw.js");
const BOOTSTRAP: &str = include_str!("../assets/bootstrap.js");
const MANIFEST: &str = include_str!("../assets/manifest.webmanifest");
const TARGET: &str = "wasm32-unknown-unknown";

fn main() -> Result {
    let mut release = true;
    let mut offline = false;
    let mut package_macos = false;
    for arg in env::args().skip(1) {
        match arg.as_str() {
            "--release" => release = true,
            "--debug" => release = false,
            "--offline" => offline = true,
            "--package-macos" => package_macos = true,
            "--help" | "-h" => {
                println!(
                    "pf-build [--release|--debug] [--offline]\nBuild the browser into rust/dist. Default: release.\npf-build --package-macos\nPackage an existing release launcher and dist on macOS."
                );
                return Ok(());
            }
            _ => return Err(format!("Unknown option {arg}").into()),
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap();
    let target_dir =
        env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from);
    let target_dir = std::path::absolute(target_dir)?;
    if package_macos {
        if env::args().len() != 2 {
            return Err("Use --package-macos without build options".into());
        }
        #[cfg(target_os = "macos")]
        return macos::package_macos(root, &target_dir);
        #[cfg(not(target_os = "macos"))]
        return Err("Run --package-macos on macOS".into());
    }
    let bindgen = tool(root, "wasm-bindgen");
    let version = Command::new(&bindgen).arg("--version").output().map_err(|_| "Missing wasm-bindgen: cargo install wasm-bindgen-cli --version 0.2.131 --locked --root rust/.tools")?;
    if !version.status.success()
        || String::from_utf8_lossy(&version.stdout)
            .split_whitespace()
            .nth(1)
            != Some("0.2.131")
    {
        return Err("Expected wasm-bindgen-cli 0.2.131 to match Cargo.lock".into());
    }
    let mut cargo = Command::new(env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo")));
    cargo
        .current_dir(root)
        .args([
            "build",
            "--locked",
            "-p",
            "pf-web",
            "--bin",
            "pf-web",
            "--target",
            TARGET,
            "--target-dir",
        ])
        .arg(&target_dir);
    if release {
        cargo.arg("--release");
    }
    if offline {
        cargo.arg("--offline");
    }
    let sysroot = Command::new(env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .args(["--print", "sysroot"])
        .output()?;
    let lib = Path::new(String::from_utf8(sysroot.stdout)?.trim()).join("lib/rustlib");
    if !lib.join(TARGET).join("lib").is_dir() {
        // Homebrew ships the Rust sources instead of prebuilt target libraries.
        // Limit bootstrap to this one Cargo subprocess; never edit toolchain settings.
        if !lib.join("src/rust/library/std/Cargo.toml").is_file() {
            return Err(
                "Install wasm32-unknown-unknown with rustup target add wasm32-unknown-unknown"
                    .into(),
            );
        }
        cargo
            .env("RUSTC_BOOTSTRAP", "1")
            .args(["-Z", "build-std=std,panic_abort"]);
        if env::var_os("CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_LINKER").is_none() {
            cargo.env(
                "CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_LINKER",
                tool(root, "wasm-ld"),
            );
        }
    }
    run(&mut cargo)?;
    let profile = if release { "release" } else { "debug" };
    let wasm = target_dir.join(TARGET).join(profile).join("pf-web.wasm");
    let stage = root.join(format!(".dist-stage-{}", std::process::id()));
    fs::create_dir(&stage)?;
    let publication = (|| -> Result {
        run(Command::new(bindgen)
            .arg(wasm)
            .args(["--target", "web", "--out-dir"])
            .arg(stage.join("pkg"))
            .args(["--out-name", "pf_web", "--no-typescript"]))?;
        finish_browser(root, &stage)?;
        publish(root, &stage)
    })();
    if stage.exists() {
        fs::remove_dir_all(&stage)?;
    }
    publication?;
    println!("Built {} ({profile})", root.join("dist").display());
    Ok(())
}

fn tool(root: &Path, name: &str) -> OsString {
    let name = format!("{name}{}", env::consts::EXE_SUFFIX);
    let local = root.join(".tools/bin").join(&name);
    if local.is_file() {
        local.into_os_string()
    } else {
        name.into()
    }
}

fn run(command: &mut Command) -> Result {
    let status = command.status()?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{command:?} exited with {status}").into())
    }
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    if from.is_symlink() {
        return Err(io::Error::other("Linked static directory"));
    }
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let path = to.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_tree(&entry.path(), &path)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), path)?;
        } else {
            return Err(io::Error::other("Static web assets must be regular files"));
        }
    }
    Ok(())
}

fn paths(root: &Path, base: &Path, out: &mut Vec<String>) -> Result {
    for entry in fs::read_dir(base)? {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        if entry.file_name().to_string_lossy().contains('\\') {
            return Err(format!("Invalid asset name: {}", path.display()).into());
        }
        if kind.is_dir() {
            paths(root, &path, out)?;
        } else if kind.is_file() {
            out.push(format!(
                "./{}",
                path.strip_prefix(root)?
                    .to_str()
                    .ok_or("invalid file name")?
                    .replace('\\', "/")
            ));
        } else {
            return Err(format!("Invalid asset: {}", path.display()).into());
        }
    }
    Ok(())
}

fn asset_paths(stage: &Path) -> Result<Vec<String>> {
    let mut assets = Vec::new();
    paths(stage, stage, &mut assets)?;
    assets.sort();
    Ok(assets)
}

fn finish_browser(root: &Path, stage: &Path) -> Result {
    let source = root.join("crates/web");
    copy_tree(&source.join("static"), &stage.join("static"))?;
    let template = fs::read_to_string(source.join("index.html"))?;
    if !template.contains("</head>") || !template.contains("</body>") {
        return Err("Missing head or body in pf-web HTML".into());
    }
    let html = template
        .lines()
        .filter(|line| !line.contains("data-trunk"))
        .collect::<Vec<_>>()
        .join("\n")
        .replace(
            "</head>",
            "  <link rel=\"manifest\" href=\"manifest.webmanifest\">\n</head>",
        )
        .replace(
            "</body>",
            "<script type=\"module\" src=\"bootstrap.js\"></script></body>",
        );
    for link in html
        .split("href=\"")
        .skip(1)
        .filter_map(|s| s.split('"').next())
    {
        if link.starts_with("static/") && !stage.join(link).is_file() {
            return Err(format!("Missing asset {link}").into());
        }
    }
    fs::write(stage.join("index.html"), html)?;
    fs::write(stage.join("manifest.webmanifest"), MANIFEST)?;
    fs::write(stage.join("bootstrap.js"), BOOTSTRAP)?;
    let assets = asset_paths(stage)?;
    let mut digest = Sha256::new();
    digest.update(SW);
    for path in &assets {
        let bytes = fs::read(stage.join(path))?;
        digest.update((path.len() as u64).to_be_bytes());
        digest.update(path);
        digest.update((bytes.len() as u64).to_be_bytes());
        digest.update(bytes);
    }
    let cache = format!("pf-rust-{:x}", digest.finalize());
    let worker = SW
        .replace("__CACHE__", &serde_json::to_string(&cache)?)
        .replace("__ASSETS__", &serde_json::to_string(&assets)?);
    fs::write(stage.join("sw.js"), worker)?;
    Ok(())
}

fn publish(root: &Path, stage: &Path) -> Result {
    let dist = root.join("dist");
    let old = root.join(format!(".dist-previous-{}", std::process::id()));
    let replacing = dist.exists();
    if replacing {
        if dist.is_symlink()
            || !dist.is_dir()
            || (!dist.join("sw.js").is_file() && fs::read_dir(&dist)?.next().is_some())
        {
            return Err(
                "rust/dist contains unrecognized output. Move it aside before building.".into(),
            );
        }
        fs::rename(&dist, &old)?;
    }
    if let Err(e) = fs::rename(stage, &dist) {
        if replacing {
            fs::rename(&old, &dist)?;
        }
        return Err(e.into());
    }
    if replacing {
        fs::remove_dir_all(&old)?;
    }
    Ok(())
}

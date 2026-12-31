use super::{Result, asset_paths, finish_browser, run};
use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

pub(super) fn package_macos(root: &Path, target: &Path) -> Result {
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        _ => return Err("Unsupported macOS architecture".into()),
    };
    let launcher = target.join("release/pf-launcher");
    if !launcher.symlink_metadata()?.is_file() {
        return Err("Expected a regular release/pf-launcher file".into());
    }
    let out = target.join("package-check");
    fs::create_dir_all(&out)?;
    let stage = out.join(format!("build-{}", std::process::id()));
    fs::create_dir(&stage)?;
    let archive = format!("ProcessFactory-macos-{arch}.zip");
    let result = (|| -> Result {
        let app = stage.join("ProcessFactory");
        fs::create_dir(&app)?;
        let binary = app.join("pf-launcher");
        fs::copy(launcher, &binary)?;
        run(Command::new("/usr/bin/lipo")
            .args(["-verify_arch", arch])
            .arg(&binary))?;
        fs::write(
            app.join("start.command"),
            include_bytes!("../assets/start.command"),
        )?;
        fs::write(
            app.join("stop.command"),
            include_bytes!("../assets/stop.command"),
        )?;
        for name in ["pf-launcher", "start.command", "stop.command"] {
            fs::set_permissions(app.join(name), fs::Permissions::from_mode(0o755))?;
        }
        verified_dist(root, &app.join("dist"))?;
        run(Command::new("/usr/bin/zip")
            .current_dir(&stage)
            .env_remove("ZIPOPT")
            .args(["-q", "-X", "-r", &archive, "ProcessFactory"]))?;
        run(Command::new("/usr/bin/unzip")
            .current_dir(&stage)
            .env_remove("UNZIP")
            .env_remove("UNZIPOPT")
            .args(["-tq", &archive]))?;
        fs::rename(stage.join(&archive), out.join(&archive))?;
        Ok(())
    })();
    let cleanup = fs::remove_dir_all(stage);
    result?;
    cleanup?;
    println!("{}", out.join(archive).display());
    Ok(())
}

fn verified_dist(root: &Path, dest: &Path) -> Result {
    let dist = root.join("dist");
    if !dist.symlink_metadata()?.is_dir() {
        return Err("Expected a regular dist directory".into());
    }
    let files = asset_paths(&dist)?;
    for name in &files {
        if let Some(ext) = Path::new(name).extension().and_then(|s| s.to_str())
            && matches!(
                ext.to_ascii_lowercase().as_str(),
                "key" | "pem" | "p12" | "env" | "sql" | "dump" | "sqlite" | "db" | "log" | "bak"
            )
        {
            return Err(format!("Unexpected asset: {name}").into());
        }
    }
    // The two bindgen outputs are opaque. Regenerate everything else with the
    // browser build's own templates, asset list and content digest.
    fs::create_dir(dest)?;
    fs::create_dir(dest.join("pkg"))?;
    for name in ["pkg/pf_web.js", "pkg/pf_web_bg.wasm"] {
        fs::copy(dist.join(name), dest.join(name))?;
    }
    finish_browser(root, dest)?;
    if files != asset_paths(dest)? {
        return Err("Unexpected or missing files in dist; rebuild with pf-build".into());
    }
    for name in files {
        if fs::read(dist.join(&name))? != fs::read(dest.join(&name))? {
            return Err(format!("Stale {name}; rebuild dist with pf-build").into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_dist_with_nested_assets_and_reject_changes() -> Result {
        let root = std::env::temp_dir().join(format!("pf build test {}", std::process::id()));
        fs::create_dir(&root)?;
        let dist = root.join("dist");
        let web = root.join("crates/web");
        fs::create_dir_all(web.join("static/fonts"))?;
        fs::write(web.join("static/fonts/test font.woff2"), "font")?;
        fs::write(web.join("index.html"), "<head></head><body></body>")?;
        fs::create_dir_all(dist.join("pkg"))?;
        fs::write(dist.join("pkg/pf_web.js"), "js")?;
        fs::write(dist.join("pkg/pf_web_bg.wasm"), "wasm")?;
        finish_browser(&root, &dist)?;
        verified_dist(&root, &root.join("valid"))?;
        fs::write(dist.join("extra.txt"), "extra")?;
        assert!(verified_dist(&root, &root.join("extra")).is_err());
        fs::remove_file(dist.join("extra.txt"))?;
        fs::write(dist.join("pkg/pf_web_bg.wasm"), "changed")?;
        assert!(verified_dist(&root, &root.join("stale")).is_err());
        fs::write(dist.join("pkg/pf_web_bg.wasm"), "wasm")?;
        std::os::unix::fs::symlink(dist.join("pkg"), dist.join("link"))?;
        assert!(verified_dist(&root, &root.join("linked")).is_err());
        fs::remove_dir_all(root)?;
        Ok(())
    }
}

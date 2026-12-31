use super::{Cluster, Result};
use std::{
    fs::{self, File, TryLockError},
    io::ErrorKind,
    path::Path,
    time::{Duration, Instant},
};

const REQUEST: &str = "launcher.stop";
const POLL: Duration = Duration::from_millis(150);

// Always acquire the gate before the lifetime lock. Holding it until shutdown
// completes prevents a restart from consuming another instance's stop request.
fn gate(root: &Path) -> Result<File> {
    let gate = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("launcher.control"))?;
    gate.try_lock()
        .map_err(|_| "Launcher start or stop already in progress")?;
    Ok(gate)
}

fn clear(root: &Path) -> Result {
    match fs::remove_file(root.join(REQUEST)) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

pub fn acquire(root: &Path) -> Result<File> {
    fs::create_dir_all(root)?;
    let _gate = gate(root)?;
    let lock = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("launcher.lock"))?;
    lock.try_lock()
        .map_err(|_| "Another launcher owns this data directory")?;
    clear(root)?;
    Ok(lock)
}

pub async fn requested(root: &Path) {
    let request = root.join(REQUEST);
    while !request.is_file() {
        tokio::time::sleep(POLL).await;
    }
}

pub fn stop(root: &Path) -> Result {
    let path = root.join("launcher.lock");
    if !root.try_exists()? {
        println!("Launcher is not running.");
        return Ok(());
    }
    let _gate = gate(root)?;
    super::restore::check_ready(root)?;
    if !path.try_exists()? {
        Cluster::confirm_stopped(root)?;
        println!("Launcher is not running.");
        return Ok(());
    }
    let lock = File::options().write(true).open(path)?;
    let start = Instant::now();
    let mut sent = false;
    loop {
        match lock.try_lock() {
            Ok(()) => {
                clear(root)?;
                Cluster::confirm_stopped(root)?;
                println!("Launcher stopped.");
                return Ok(());
            }
            Err(TryLockError::Error(e)) => return Err(e.into()),
            Err(TryLockError::WouldBlock) => (),
        }
        if !sent {
            if let Err(e) = File::create_new(root.join(REQUEST))
                && e.kind() != ErrorKind::AlreadyExists
            {
                return Err(e.into());
            }
            sent = true;
        }
        if start.elapsed() > Duration::from_secs(90) {
            return Err("Timed out waiting for shutdown; request remains pending".into());
        }
        std::thread::sleep(POLL);
    }
}

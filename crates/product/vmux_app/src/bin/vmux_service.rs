use std::fs::OpenOptions;
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use bevy_app::prelude::*;
use tokio::sync::mpsc;
use vmux_app::runner::HeadlessTokioRunner;
use vmux_ecs::service::{Executor, Wake};
use vmux_profile::driver::logging::{PanicHook, RollingLog};
use vmux_profile::driver::service::ServiceRuntimeFiles;
use vmux_profile::{DataLease, ServicePaths};
use vmux_service::server::{Daemon, ExitSignal, SocketListener};
use vmux_service::{DaemonBinary, DaemonIdentity};

fn main() {
    PanicHook::install_for_service();
    let _lease = match DataLease::daemon() {
        Ok(lease) => lease,
        Err(error) => {
            eprintln!("Cannot start Vmux service: {error}");
            std::process::exit(1);
        }
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("failed to create tokio runtime");

    let (wake_tx, wake_rx) = mpsc::unbounded_channel();
    let (signal_tx, signal_rx) = mpsc::channel(1);
    let listener = runtime.block_on(start_daemon(signal_tx.clone()));
    let handle = vmux_app::ecs::TokioRuntimeOps(&runtime).handle().clone();
    let mut app = App::new();
    app.add_plugins(vmux_app::VmuxPlugin::builder().daemon().build())
        .set_runner(
            HeadlessTokioRunner::new(handle)
                .with_wake_channel(wake_rx)
                .with_shutdown_channel(signal_rx)
                .into_runner(),
        );
    app.world_mut().spawn((
        Daemon,
        SocketListener(Some(listener)),
        Wake(wake_tx),
        Executor(vmux_app::ecs::TokioRuntimeOps(&runtime).handle().clone()),
        ExitSignal(signal_tx),
    ));
    app.run();
    drop(app);
    drop(runtime);
    ServiceRuntimeFiles::remove(&ServicePaths::current());
}

async fn start_daemon(signal_tx: mpsc::Sender<()>) -> tokio::net::UnixListener {
    let paths = ServicePaths::current();
    let dir = ServicePaths::dir();
    std::fs::create_dir_all(&dir).expect("failed to create service dir");
    #[cfg(unix)]
    let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));

    RollingLog::for_service(&paths).init_subscriber("info", false);

    let socket = paths.socket();
    let _ = std::fs::remove_file(&socket);

    let pid = std::process::id();
    write_pid_file(&dir, &paths.pid(), pid).expect("failed to write PID file");
    DaemonBinary::current()
        .and_then(|daemon| DaemonIdentity::record(&daemon))
        .expect("failed to write service identity file");

    let listener = tokio::net::UnixListener::bind(&socket).expect("failed to bind Unix socket");
    #[cfg(unix)]
    let _ = std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600));

    tracing::info!(
        target: "vmux_service::startup",
        version = env!("CARGO_PKG_VERSION"),
        profile = ServicePaths::build_profile(),
        pid,
        socket = %socket.display(),
        "vmux_service started"
    );

    let mut sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("install SIGTERM handler");
    tokio::spawn(async move {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = sigterm.recv() => {}
        }
        tracing::info!("shutdown signal received, cleaning up");
        ServiceRuntimeFiles::remove(&paths);
        let _ = signal_tx.send(()).await;
    });

    listener
}

static PID_TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn write_pid_file(dir: &Path, path: &Path, pid: u32) -> std::io::Result<()> {
    let body = pid.to_string();
    for _ in 0..16 {
        let seq = PID_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let temp_path = dir.join(format!(".service.pid.{pid}.{seq}.tmp"));
        let mut file = match OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temp_path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };
        let result = file
            .write_all(body.as_bytes())
            .and_then(|_| file.sync_all())
            .and_then(|_| {
                drop(file);
                std::fs::rename(&temp_path, path)
            });
        if result.is_err() {
            let _ = std::fs::remove_file(&temp_path);
        }
        return result;
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "exhausted temporary PID file names",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_pid_file_publishes_atomically_and_replaces_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let pid_path = dir.path().join("service.pid");
        write_pid_file(dir.path(), &pid_path, 4242).unwrap();
        assert_eq!(std::fs::read_to_string(&pid_path).unwrap(), "4242");
        let entries: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(entries.len(), 1);

        #[cfg(unix)]
        {
            let outside = tempfile::tempdir().unwrap();
            let sentinel = outside.path().join("sentinel");
            std::fs::write(&sentinel, "untouched").unwrap();
            std::fs::remove_file(&pid_path).unwrap();
            std::os::unix::fs::symlink(&sentinel, &pid_path).unwrap();
            write_pid_file(dir.path(), &pid_path, 9999).unwrap();
            assert_eq!(std::fs::read_to_string(&pid_path).unwrap(), "9999");
            assert_eq!(std::fs::read_to_string(&sentinel).unwrap(), "untouched");
            assert!(
                !std::fs::symlink_metadata(&pid_path)
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
        }
    }
}

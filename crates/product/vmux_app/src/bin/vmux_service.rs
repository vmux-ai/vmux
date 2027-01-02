use std::{fs, process};

use bevy_app::prelude::*;
use tokio::net::UnixListener;
use tokio::runtime::Builder;
use tokio::signal;
use tokio::signal::unix::{self, SignalKind};
use tokio::sync::mpsc;
use vmux_app::runner::{AppRunner, HeadlessTokioRunner};
use vmux_path::{AtomicPublication, FileModeSet, SecurePath};
use vmux_profile::driver::logging::{PanicHook, RollingLog, SubscriberInstalled};
use vmux_profile::driver::service::ServiceRuntimeFiles;
use vmux_profile::{
    BUILD_PROFILE, DaemonLease, DataLease, Paths, ServicePaths, ServiceRuntimeFiles,
};
use vmux_service::{Daemon, DaemonBinary, DaemonIdentity, ExitSignal, SocketListener};
use vmux_transport::{Executor, Wake};

fn main() {
    let _ = PanicHook::from(());
    let _lease = match DataLease::try_from(DaemonLease) {
        Ok(lease) => lease,
        Err(error) => {
            eprintln!("Cannot start Vmux service: {error}");
            process::exit(1);
        }
    };
    let runtime = match Builder::new_multi_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("Cannot start Vmux service: failed to create tokio runtime: {error}");
            process::exit(1);
        }
    };

    let (wake_tx, wake_rx) = mpsc::unbounded_channel();
    let (signal_tx, signal_rx) = mpsc::channel(1);
    let shutdown_tx = signal_tx.clone();
    let startup: Result<UnixListener, String> = runtime.block_on(async move {
        let paths = ServicePaths::from(());
        let dir = ServicePaths::from(()).dir;
        fs::create_dir_all(&dir)
            .map_err(|error| format!("failed to create service dir: {error}"))?;
        let _ = FileModeSet::try_from((dir.as_path(), SecurePath::PRIVATE_DIR_MODE));

        let _ = SubscriberInstalled::from((&RollingLog::from(&paths), "info", false));

        let socket = paths.socket.clone();
        let _ = fs::remove_file(&socket);

        let pid = process::id();
        AtomicPublication::from((paths.pid.as_path(), pid.to_string().as_bytes()))
            .result
            .map_err(|error| format!("failed to write PID file: {error}"))?;
        DaemonBinary::try_from(())
            .and_then(|daemon| DaemonIdentity::try_from(daemon.0.as_path()))
            .and_then(|identity| <()>::try_from(&identity))
            .map_err(|error| format!("failed to write service identity file: {error}"))?;

        let listener = UnixListener::bind(&socket)
            .map_err(|error| format!("failed to bind Unix socket: {error}"))?;
        let _ = FileModeSet::try_from((socket.as_path(), SecurePath::PRIVATE_FILE_MODE));

        tracing::info!(
            target: "vmux_service::startup",
            version = env!("CARGO_PKG_VERSION"),
            profile = BUILD_PROFILE,
            pid,
            socket = %socket.display(),
            "vmux_service started"
        );

        let mut sigterm = unix::signal(SignalKind::terminate())
            .map_err(|error| format!("failed to install SIGTERM handler: {error}"))?;
        tokio::spawn(async move {
            tokio::select! {
                _ = signal::ctrl_c() => {}
                _ = sigterm.recv() => {}
            }
            tracing::info!("shutdown signal received, cleaning up");
            let _ = ServiceRuntimeFiles::from(&paths);
            let _ = shutdown_tx.send(()).await;
        });

        Ok(listener)
    });
    let listener = match startup {
        Ok(listener) => listener,
        Err(error) => {
            tracing::error!("{error}");
            eprintln!("Cannot start Vmux service: {error}");
            process::exit(1);
        }
    };
    let handle = runtime.handle().clone();
    let mut app = App::new();
    app.add_plugins(vmux_app::DaemonAppPlugins)
        .set_runner(AppRunner::from(
            HeadlessTokioRunner::new(handle)
                .with_wake_channel(wake_rx)
                .with_shutdown_channel(signal_rx),
        ));
    app.world_mut().spawn((
        Daemon,
        SocketListener(Some(listener)),
        Wake(wake_tx),
        Executor(runtime.handle().clone()),
        ExitSignal(signal_tx),
    ));
    app.run();
    drop(app);
    drop(runtime);
    let _ = ServiceRuntimeFiles::from(&ServicePaths::from(()));
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn write_pid_file_publishes_atomically_and_replaces_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let pid_path = dir.path().join("service.pid");
        AtomicPublication::from((pid_path.as_ref(), 4242_u32.to_string().as_bytes()))
            .result
            .unwrap();
        assert_eq!(fs::read_to_string(&pid_path).unwrap(), "4242");
        let entries: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(entries.len(), 1);

        #[cfg(unix)]
        {
            let outside = tempfile::tempdir().unwrap();
            let sentinel = outside.path().join("sentinel");
            fs::write(&sentinel, "untouched").unwrap();
            fs::remove_file(&pid_path).unwrap();
            symlink(&sentinel, &pid_path).unwrap();
            AtomicPublication::from((pid_path.as_ref(), 9999_u32.to_string().as_bytes()))
                .result
                .unwrap();
            assert_eq!(fs::read_to_string(&pid_path).unwrap(), "9999");
            assert_eq!(fs::read_to_string(&sentinel).unwrap(), "untouched");
            assert!(
                !fs::symlink_metadata(&pid_path)
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
        }
    }
}

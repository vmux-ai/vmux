use bevy_app::prelude::*;
use tokio::sync::mpsc;
use vmux_app::runner::HeadlessTokioRunner;
use vmux_ecs::service::{Executor, Wake};
use vmux_profile::driver::logging::{PanicHook, RollingLog};
use vmux_profile::driver::service::ServiceRuntimeFiles;
use vmux_profile::{DataLease, ServicePaths};
use vmux_service::DaemonBinary;
use vmux_service::server::{Daemon, ExitSignal, SocketListener};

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
    let listener = runtime.block_on(DaemonBootstrap::start(signal_tx.clone()));
    let handle = runtime.handle().clone();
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
        Executor(runtime.handle().clone()),
        ExitSignal(signal_tx),
    ));
    app.run();
    drop(app);
    drop(runtime);
    ServiceRuntimeFiles::remove(&ServicePaths::current());
}

struct DaemonBootstrap;

impl DaemonBootstrap {
    async fn start(signal_tx: mpsc::Sender<()>) -> tokio::net::UnixListener {
        let paths = ServicePaths::current();
        let dir = ServicePaths::dir();
        std::fs::create_dir_all(&dir).expect("failed to create service dir");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        }

        RollingLog::for_service(&paths).init_subscriber("info", false);

        let pid = std::process::id();
        std::fs::write(paths.pid(), pid.to_string()).expect("failed to write PID file");
        DaemonBinary::current()
            .and_then(|daemon| daemon.record_identity())
            .expect("failed to write service identity file");

        let socket = paths.socket();
        let _ = std::fs::remove_file(&socket);
        let listener = tokio::net::UnixListener::bind(&socket).expect("failed to bind Unix socket");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600));
        }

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
}

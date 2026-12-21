#[cfg(feature = "relaunch")]
use std::path::Path;

#[cfg(feature = "shutdown-signal")]
use vmux_ecs::channel::MessageSender;

#[cfg(feature = "relaunch")]
use crate::driver::relaunch::RelaunchProcess;
#[cfg(feature = "shutdown-signal")]
use crate::shutdown_signal::ShutdownRequested;

pub(super) struct UnixPlatform;

impl UnixPlatform {
    #[cfg(feature = "relaunch")]
    pub(super) fn spawn_relaunch(
        exe: &Path,
        profile: &str,
        data_dir: Option<&str>,
    ) -> Result<(), String> {
        let dyld = std::env::var("DYLD_LIBRARY_PATH").ok();
        let args = RelaunchProcess::plan(
            exe,
            std::process::id(),
            dyld.as_deref(),
            Some(profile),
            data_dir,
        );
        std::process::Command::new("sh")
            .args(&args)
            .spawn()
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    #[cfg(feature = "shutdown-signal")]
    pub(super) async fn run_shutdown_signal_loop(
        sender: MessageSender<ShutdownRequested>,
        wake: impl FnOnce() + Send,
    ) {
        let mut terminate =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                .expect("install termination signal");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = terminate.recv() => {}
        }
        let _ = vmux_ecs::channel::MessageSenderOps(&sender).send(ShutdownRequested);
        wake();
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = terminate.recv() => {}
        }
        std::process::exit(130);
    }
}

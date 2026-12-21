#[cfg(feature = "relaunch")]
use std::ffi::OsString;
#[cfg(feature = "relaunch")]
use std::path::Path;

#[cfg(feature = "shutdown-signal")]
use vmux_ecs::channel::MessageSender;

#[cfg(feature = "relaunch")]
use crate::relaunch::UnixRelaunchSpec;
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
        let args = Vec::<OsString>::from(UnixRelaunchSpec {
            exe,
            pid: std::process::id(),
            dyld_library_path: dyld.as_deref(),
            profile: Some(profile),
            data_dir,
        });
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
        let _ = sender.send(ShutdownRequested);
        wake();
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = terminate.recv() => {}
        }
        std::process::exit(130);
    }
}

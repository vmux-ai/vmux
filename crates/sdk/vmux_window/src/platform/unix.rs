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

#[cfg(feature = "relaunch")]
pub(super) struct UnixRelaunch<'a> {
    pub(super) exe: &'a Path,
    pub(super) profile: &'a str,
    pub(super) data_dir: Option<&'a str>,
}

#[cfg(feature = "relaunch")]
impl UnixRelaunch<'_> {
    pub(super) fn spawn(self) -> Result<(), String> {
        let dyld = std::env::var("DYLD_LIBRARY_PATH").ok();
        let args = Vec::<OsString>::from(UnixRelaunchSpec {
            exe: self.exe,
            pid: std::process::id(),
            dyld_library_path: dyld.as_deref(),
            profile: Some(self.profile),
            data_dir: self.data_dir,
        });
        std::process::Command::new("sh")
            .args(&args)
            .spawn()
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

#[cfg(feature = "shutdown-signal")]
pub(super) struct UnixShutdownSignal<F> {
    pub(super) sender: MessageSender<ShutdownRequested>,
    pub(super) wake: F,
}

#[cfg(feature = "shutdown-signal")]
impl<F: FnOnce() + Send> UnixShutdownSignal<F> {
    pub(super) async fn run(self) {
        let mut terminate =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                .expect("install termination signal");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = terminate.recv() => {}
        }
        let _ = self.sender.send(ShutdownRequested);
        (self.wake)();
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = terminate.recv() => {}
        }
        std::process::exit(130);
    }
}

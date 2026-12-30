#[cfg(feature = "relaunch")]
use std::ffi::OsString;
#[cfg(feature = "relaunch")]
use std::path::Path;
#[cfg(any(feature = "relaunch", feature = "shutdown-signal"))]
use std::process;

#[cfg(feature = "shutdown-signal")]
use tokio::signal;
#[cfg(feature = "shutdown-signal")]
use tokio::signal::unix::{self as unix_signal, SignalKind};
#[cfg(feature = "shutdown-signal")]
use vmux_ecs::channel::MessageSender;

#[cfg(feature = "shutdown-signal")]
use super::ShutdownSignalFuture;
#[cfg(feature = "relaunch")]
use crate::relaunch::UnixRelaunchSpec;
#[cfg(feature = "shutdown-signal")]
use crate::shutdown_signal::ShutdownRequested;

#[cfg(feature = "relaunch")]
pub(super) struct UnixRelaunch<'a> {
    pub(super) exe: &'a Path,
    pub(super) profile: &'a str,
    pub(super) data_dir: Option<&'a str>,
    pub(super) dyld_library_path: Option<&'a str>,
}

#[cfg(feature = "relaunch")]
impl TryFrom<UnixRelaunch<'_>> for () {
    type Error = String;

    fn try_from(relaunch: UnixRelaunch<'_>) -> Result<Self, Self::Error> {
        let args = Vec::<OsString>::from(UnixRelaunchSpec {
            exe: relaunch.exe,
            pid: process::id(),
            dyld_library_path: relaunch.dyld_library_path,
            profile: Some(relaunch.profile),
            data_dir: relaunch.data_dir,
        });
        process::Command::new("sh")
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
impl<F: FnOnce() + Send + 'static> From<UnixShutdownSignal<F>> for ShutdownSignalFuture {
    fn from(shutdown: UnixShutdownSignal<F>) -> Self {
        Self(Box::pin(async move {
            let mut terminate =
                unix_signal::signal(SignalKind::terminate()).expect("install termination signal");
            tokio::select! {
                _ = signal::ctrl_c() => {}
                _ = terminate.recv() => {}
            }
            let _ = shutdown.sender.send(ShutdownRequested);
            (shutdown.wake)();
            tokio::select! {
                _ = signal::ctrl_c() => {}
                _ = terminate.recv() => {}
            }
            process::exit(130);
        }))
    }
}

#[cfg(not(unix))]
pub(crate) use fallback::FallbackRunnerPlatformPlugin as RunnerPlatformPlugin;
#[cfg(unix)]
pub(crate) use unix::UnixRunnerPlatformPlugin as RunnerPlatformPlugin;

#[cfg(not(unix))]
mod fallback;
#[cfg(unix)]
mod unix;

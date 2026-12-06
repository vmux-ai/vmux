#[cfg(not(feature = "recording"))]
pub(crate) use recording::RecordingDisabledPlugin;
#[cfg(not(feature = "screenshots"))]
pub(crate) use screenshots::ScreenshotsDisabledPlugin;
#[cfg(not(feature = "updater"))]
pub(crate) use updater::UpdaterDisabledPlugin;

#[cfg(not(feature = "recording"))]
mod recording;
#[cfg(not(feature = "screenshots"))]
mod screenshots;
#[cfg(not(feature = "updater"))]
mod updater;

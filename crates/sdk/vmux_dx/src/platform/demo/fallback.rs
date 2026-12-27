use std::error::Error;
use std::path::Path;
use std::process::{Child, Command};

use super::{
    AppCommandConfigured, AppStopped, CapturedScreenshot, DisplayUnlocked, MatchingPids,
    OsWallpaperPath, SampledProcesses, StudioScreenshotSupported,
};
use crate::Result;
use crate::demo::run::telemetry::SamplePhase;
use crate::demo::screenshot::ScreenshotRequest;

impl TryFrom<()> for StudioScreenshotSupported {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((): ()) -> Result<Self> {
        Err("vmux dx screenshot requires macOS with Screen Recording permission".into())
    }
}

impl TryFrom<&ScreenshotRequest> for CapturedScreenshot {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(_request: &ScreenshotRequest) -> Result<Self> {
        Err("vmux dx screenshot requires macOS with Screen Recording permission".into())
    }
}

impl TryFrom<()> for DisplayUnlocked {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((): ()) -> Result<Self> {
        Ok(Self)
    }
}

impl From<()> for OsWallpaperPath {
    fn from((): ()) -> Self {
        Self(None)
    }
}

impl From<&mut Command> for AppCommandConfigured {
    fn from(_command: &mut Command) -> Self {
        Self
    }
}

impl From<(u32, &Path, &Path, &str, SamplePhase)> for SampledProcesses {
    fn from(_input: (u32, &Path, &Path, &str, SamplePhase)) -> Self {
        Self(None)
    }
}

impl From<(&Path, &Path)> for MatchingPids {
    fn from(_input: (&Path, &Path)) -> Self {
        Self(Vec::new())
    }
}

impl From<(Child, &Path, &Path)> for AppStopped {
    fn from((mut app, _demo_app, _data_dir): (Child, &Path, &Path)) -> Self {
        let _ = app.kill();
        let _ = app.wait();
        Self
    }
}

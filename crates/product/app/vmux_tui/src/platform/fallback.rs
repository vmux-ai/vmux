#[cfg(feature = "runtime")]
use std::fs;
use std::fs::OpenOptions;
#[cfg(feature = "runtime")]
use std::path::Path;

#[cfg(feature = "runtime")]
use vmux_setting::ResolvedScheme;

use super::RegularReadFlags;
#[cfg(feature = "runtime")]
use super::{LoginShell, PipeOpenFlags, PreviewOpenPrepared, SystemAppearanceScheme};
#[cfg(feature = "framework")]
use super::{PendingTerminationSignal, TerminationSignalsInstalled, TtyDevicePath};
#[cfg(feature = "window")]
use super::{WindowPresentRequest, WindowPresented};

impl From<&mut OpenOptions> for RegularReadFlags {
    fn from(_options: &mut OpenOptions) -> Self {
        Self(())
    }
}

#[cfg(feature = "runtime")]
impl From<(&Path, &mut OpenOptions)> for PreviewOpenPrepared {
    fn from((path, _options): (&Path, &mut OpenOptions)) -> Self {
        Self(fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_file()))
    }
}

#[cfg(feature = "runtime")]
impl From<&mut OpenOptions> for PipeOpenFlags {
    fn from(_options: &mut OpenOptions) -> Self {
        Self(())
    }
}

#[cfg(feature = "runtime")]
impl From<()> for LoginShell {
    fn from((): ()) -> Self {
        Self(None)
    }
}

#[cfg(feature = "framework")]
impl From<()> for TtyDevicePath {
    fn from((): ()) -> Self {
        Self(None)
    }
}

#[cfg(feature = "framework")]
impl From<()> for TerminationSignalsInstalled {
    fn from((): ()) -> Self {
        Self(())
    }
}

#[cfg(feature = "framework")]
impl From<()> for PendingTerminationSignal {
    fn from((): ()) -> Self {
        Self(None)
    }
}

#[cfg(feature = "runtime")]
impl From<()> for SystemAppearanceScheme {
    fn from((): ()) -> Self {
        Self(ResolvedScheme::Dark)
    }
}

#[cfg(feature = "window")]
impl From<WindowPresentRequest<'_>> for WindowPresented {
    fn from(request: WindowPresentRequest<'_>) -> Self {
        let _ = (
            request.entity,
            request.width,
            request.height,
            request.scale,
            request.bg,
            request.pixels,
        );
        Self(true)
    }
}

use std::path::{Path, PathBuf};

#[cfg(not(any(unix, windows)))]
mod fallback;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

pub(crate) struct PermissionsModeSet(pub(crate) ());

pub(crate) struct FilePermissionsModeSet(pub(crate) ());

pub(crate) struct DirAllCreatedWithMode(pub(crate) ());

pub(crate) struct CreateModeApplied(pub(crate) ());

pub(crate) struct ParentDirSynced(pub(crate) ());

pub(crate) struct RegularOpenFlagsApplied(pub(crate) ());

pub(crate) struct IsExecutable(pub(crate) bool);

#[derive(Clone, Copy)]
pub(crate) struct ExecutableLookup<'a>(pub(crate) &'a Path, pub(crate) &'a str);

#[derive(Clone, Copy)]
pub(crate) struct WindowsExecutableLookup<'a>(
    pub(crate) crate::WindowsPathExt<'a>,
    pub(crate) &'a Path,
    pub(crate) &'a str,
);

pub(crate) struct HomeDir(pub(crate) Option<PathBuf>);

pub(crate) struct FallbackExecutableDirs(pub(crate) &'static [&'static str]);

pub(crate) struct FileUrlPath(pub(crate) Option<PathBuf>);

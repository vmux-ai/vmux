#[cfg(not(any(unix, target_os = "windows")))]
mod fallback;
#[cfg(unix)]
mod unix;
#[cfg(any(target_os = "windows", test))]
mod win32_spec;
#[cfg(target_os = "windows")]
mod windows;

pub(crate) struct RegularReadFlagsApplied(pub(crate) ());

pub(crate) struct RegularNonReparse(pub(crate) bool);

pub(crate) struct ArchiveSymlinkCreated(pub(crate) ());

pub(crate) struct ArchiveModeSet(pub(crate) ());

pub(crate) struct SameFileVerified(pub(crate) ());

#[cfg(feature = "jobs")]
pub(crate) struct ExecutableMarked(pub(crate) ());

pub(crate) struct BinLinkStaged(pub(crate) ());

pub(crate) struct StagedBinReplaced(pub(crate) ());

#[cfg(feature = "jobs")]
pub(crate) struct CopiedBinMatched(pub(crate) bool);

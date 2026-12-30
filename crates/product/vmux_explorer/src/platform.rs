#[cfg(not(unix))]
pub(crate) use fallback::SameEntry;
#[cfg(unix)]
pub(crate) use unix::SameEntry;

#[cfg(not(unix))]
mod fallback;
#[cfg(unix)]
mod unix;

#[cfg(feature = "development")]
pub(crate) mod cli_package;
#[cfg(feature = "development")]
pub(crate) mod compiler_lint;
#[cfg(feature = "development")]
pub(crate) mod debug;
pub(crate) mod fs;
#[cfg(feature = "development")]
pub(crate) mod package;
#[allow(dead_code)]
#[cfg(feature = "development")]
pub(crate) mod product;
#[cfg(feature = "development")]
pub(crate) mod repository;
#[cfg(feature = "development")]
pub(crate) mod reset;
#[cfg(feature = "development")]
pub(crate) mod setup;
#[cfg(all(test, feature = "development"))]
mod setup_tests;
pub(crate) mod signals;
#[cfg(feature = "development")]
pub(crate) mod source;
#[cfg(feature = "development")]
pub(crate) mod storage;
#[cfg(feature = "development")]
pub(crate) mod tooling;
#[cfg(feature = "development")]
pub(crate) mod tui;
#[cfg(feature = "development")]
pub(crate) mod update;
#[cfg(feature = "development")]
pub(crate) mod workflow;
#[cfg(feature = "development")]
pub(crate) mod workspace;

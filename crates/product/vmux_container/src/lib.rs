#[cfg(feature = "host")]
pub use cli::ContainerCliPlugin;

#[cfg(feature = "host")]
#[vmux_manifest::manifest("vmux.ron")]
pub(crate) struct Feature;

#[cfg(feature = "host")]
#[vmux_page::page(page = "vm")]
pub struct ContainerPlugin;

#[cfg(feature = "host")]
#[vmux_page::page(page = "docker")]
pub(crate) struct Docker;

#[cfg(feature = "host")]
#[vmux_page::page(page = "containers")]
pub(crate) struct Containers;

#[cfg(feature = "host")]
#[vmux_page::page(page = "http")]
pub(crate) struct HttpExplorer;

#[cfg(feature = "host")]
#[vmux_page::page(page = "sql")]
pub(crate) struct SqlExplorer;

pub mod event;
pub mod explorer;

#[cfg(feature = "host")]
mod cli;
#[cfg(feature = "host")]
mod control;
#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
mod inventory;
#[cfg(feature = "host")]
mod platform;
#[cfg(feature = "host")]
mod storage;
#[cfg(feature = "ui")]
pub mod ui;

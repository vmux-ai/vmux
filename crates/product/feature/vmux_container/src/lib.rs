#[cfg(host)]
pub use cli::ContainerCliPlugin;

#[vmux_feature::manifest("feature.ron")]
pub(crate) struct Feature;

#[vmux_page::page(page = "vm")]
pub struct ContainerPlugin;

#[cfg(host)]
#[vmux_page::page(page = "docker")]
pub(crate) struct Docker;

#[cfg(host)]
#[vmux_page::page(page = "containers")]
pub(crate) struct Containers;

#[cfg(host)]
#[vmux_page::page(page = "http")]
pub(crate) struct HttpExplorer;

#[cfg(host)]
#[vmux_page::page(page = "sql")]
pub(crate) struct SqlExplorer;

pub mod event;
pub mod explorer;

#[cfg(host)]
mod cli;
#[cfg(host)]
mod control;
#[cfg(host)]
mod driver;
#[cfg(host)]
mod host;
#[cfg(host)]
mod inventory;
#[cfg(ui)]
pub mod ui;

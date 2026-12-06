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

pub mod event;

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

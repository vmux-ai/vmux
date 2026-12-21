#[cfg(all(feature = "host", not(target_os = "ios")))]
pub use cli::ContainerCliPlugin;

#[cfg(all(feature = "host", not(target_os = "ios")))]
#[vmux_feature::manifest("feature.ron")]
pub(crate) struct Feature;

#[cfg(all(feature = "host", not(target_os = "ios")))]
#[vmux_page::page(page = "vm")]
pub struct ContainerPlugin;

#[cfg(all(feature = "host", not(target_os = "ios")))]
#[vmux_page::page(page = "docker")]
pub(crate) struct Docker;

#[cfg(all(feature = "host", not(target_os = "ios")))]
#[vmux_page::page(page = "containers")]
pub(crate) struct Containers;

#[cfg(all(feature = "host", not(target_os = "ios")))]
#[vmux_page::page(page = "http")]
pub(crate) struct HttpExplorer;

#[cfg(all(feature = "host", not(target_os = "ios")))]
#[vmux_page::page(page = "sql")]
pub(crate) struct SqlExplorer;

pub mod event;
pub mod explorer;

#[cfg(all(feature = "host", not(target_os = "ios")))]
mod cli;
#[cfg(all(feature = "host", not(target_os = "ios")))]
mod control;
#[cfg(all(feature = "host", not(target_os = "ios")))]
mod driver;
#[cfg(all(feature = "host", not(target_os = "ios")))]
mod host;
#[cfg(all(feature = "host", not(target_os = "ios")))]
mod inventory;
#[cfg(all(feature = "host", not(target_os = "ios")))]
mod platform;
#[cfg(all(feature = "ui", any(target_os = "ios", target_os = "macos")))]
pub mod ui;

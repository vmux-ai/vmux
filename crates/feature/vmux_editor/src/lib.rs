#[cfg(host)]
pub use host::{
    ContractPlugin, EditorPlugin, FileToolPlugin, FileView, FileViewModeRequest,
    GlobalSearchRequest, LspPlugin, StackExplorerVisibility, contract, edit, encoding, fold,
    keymap, lsp, markdown, shape, tool,
};
#[cfg(host)]
pub use project::ProjectRoute;

pub(crate) struct Feature;

impl vmux_feature::manifest::FeatureManifestSource for Feature {
    const SOURCE: &'static str = include_str!("feature.ron");
}

pub(crate) mod event;
mod picker;
pub(crate) mod project;
mod text;

#[cfg(ui)]
pub mod ui;

#[cfg(host)]
pub(crate) mod driver;
#[cfg(host)]
pub mod host;

#[cfg(all(host, feature = "host"))]
pub use host::{
    ContractPlugin, EditorPlugin, FileView, FileViewModeRequest, GlobalSearchRequest, LspPlugin,
    StackExplorerVisibility, contract, edit, encoding, fold, keymap, lsp, markdown, shape,
};
#[cfg(all(host, feature = "host"))]
pub use project::ProjectRoute;
pub use settings::{
    EXPLORER_DEFAULT_WIDTH, EXPLORER_MAX_WIDTH, EXPLORER_MIN_WIDTH, EditorSettings,
    ExplorerSettings, LspServerOverride, LspSettings,
};
#[cfg(all(host, any(feature = "tool", feature = "host")))]
pub use tool::FileToolPlugin;

#[vmux_feature::manifest("feature.ron")]
pub(crate) struct Feature;

#[cfg(feature = "host")]
pub(crate) mod event;
#[cfg(feature = "host")]
mod picker;
#[cfg(feature = "host")]
pub(crate) mod project;
pub mod settings;
#[cfg(feature = "host")]
mod text;

#[cfg(all(ui, feature = "host"))]
pub mod ui;

#[cfg(all(host, feature = "host"))]
pub(crate) mod driver;
#[cfg(all(host, feature = "host"))]
pub mod host;
#[cfg(all(host, any(feature = "tool", feature = "host")))]
pub mod tool;

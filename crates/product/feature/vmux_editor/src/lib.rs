#[cfg(feature = "host")]
pub use host::{
    ContractPlugin, EditorPlugin, FileView, FileViewModeRequest, GlobalSearchRequest, LspPlugin,
    StackExplorerVisibility, contract, edit, encoding, fold, keymap, lsp, markdown, shape,
};
#[cfg(feature = "host")]
pub use project::ProjectRoute;
pub use settings::{
    EXPLORER_DEFAULT_WIDTH, EXPLORER_MAX_WIDTH, EXPLORER_MIN_WIDTH, EditorSettings,
    ExplorerSettings, LspServerOverride, LspSettings,
};
#[cfg(any(feature = "tool", feature = "host"))]
pub use tool::FileToolPlugin;

#[cfg(any(feature = "tool", feature = "host"))]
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

#[cfg(all(
    feature = "ui",
    feature = "host",
    any(target_os = "ios", target_os = "macos")
))]
pub mod ui;

#[cfg(feature = "host")]
pub(crate) mod driver;
#[cfg(feature = "host")]
pub mod host;
#[cfg(feature = "host")]
pub(crate) mod platform;
#[cfg(any(feature = "tool", feature = "host"))]
pub mod tool;

#[cfg(all(feature = "host", not(target_os = "ios")))]
pub use host::{
    ContractPlugin, EditorPlugin, FileView, FileViewModeRequest, GlobalSearchRequest, LspPlugin,
    StackExplorerVisibility, contract, edit, encoding, fold, keymap, lsp, markdown, shape,
};
#[cfg(all(feature = "host", not(target_os = "ios")))]
pub use project::ProjectRoute;
pub use settings::{
    EXPLORER_DEFAULT_WIDTH, EXPLORER_MAX_WIDTH, EXPLORER_MIN_WIDTH, EditorSettings,
    ExplorerSettings, LspServerOverride, LspSettings,
};
#[cfg(all(any(feature = "tool", feature = "host"), not(target_os = "ios")))]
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

#[cfg(all(feature = "host", not(target_os = "ios")))]
pub(crate) mod driver;
#[cfg(all(feature = "host", not(target_os = "ios")))]
pub mod host;
#[cfg(all(feature = "host", not(target_os = "ios")))]
pub(crate) mod platform;
#[cfg(all(any(feature = "tool", feature = "host"), not(target_os = "ios")))]
pub mod tool;

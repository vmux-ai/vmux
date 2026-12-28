pub use buffer::{EditorBuffer, EditorBufferPlugin, EditorBufferSyncSet};
#[cfg(feature = "host")]
pub use host::{
    ContractPlugin, EditorPlugin, FileView, FileViewModeRequest, GlobalSearchRequest, LspPlugin,
    contract, edit, encoding, fold, keymap, lsp, markdown, shape,
};
pub use settings::{
    EXPLORER_DEFAULT_WIDTH, EXPLORER_MAX_WIDTH, EXPLORER_MIN_WIDTH, EditorSettings,
    ExplorerSettings, LspServerOverride, LspSettings,
};
#[cfg(any(feature = "tool", feature = "host"))]
pub use tool::FileToolPlugin;

#[cfg(any(feature = "tool", feature = "host"))]
#[vmux_feature::manifest("vmux.ron")]
pub(crate) struct Feature;

pub mod buffer;
pub mod display_map;
#[cfg(feature = "host")]
pub(crate) mod event;
#[cfg(feature = "host")]
mod picker;
pub mod rope;
pub mod settings;
#[cfg(feature = "host")]
mod text;

#[cfg(all(feature = "ui", feature = "host"))]
pub mod ui;

#[cfg(feature = "host")]
pub mod host;
#[cfg(feature = "host")]
pub(crate) mod platform;
#[cfg(feature = "host")]
pub(crate) mod storage;
#[cfg(any(feature = "tool", feature = "host"))]
pub mod tool;

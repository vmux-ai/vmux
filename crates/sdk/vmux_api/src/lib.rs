pub use bin_event::{
    AgentRequestContract, BinEvent, HostEvent, PageReady, TypedPayloadEncoder, UiEmitPayload,
    UiEvent, UiEventRegistrar, UiEventSet,
};
pub use fs::FileDirEntry;
pub use icon::{BuiltinIcon, PageIcon};
pub use json_schema::{JsonSchema, JsonSchemaError, JsonSchemaType, JsonSchemaValueCheck};
#[cfg(feature = "bevy")]
pub use page::UiEventPermissions;
pub use page_metadata::{PageIdentity, PageMetadata};
pub use process_id::ProcessId;
pub use project::{ProjectBranch, ProjectDirectoryMatch, ProjectRow, ProjectRowKind};
pub use route::{CanonicalRoute, InvalidVmuxRoute, RouteMatch, RoutePattern, VmuxRoute};
pub use secret::Secret;
pub use terminal::{
    AnsiPalette, CursorShape, CursorStyle, FLAG_BLINK, FLAG_BOLD, FLAG_DASHED_UNDERLINE, FLAG_DIM,
    FLAG_DOTTED_UNDERLINE, FLAG_DOUBLE_UNDERLINE, FLAG_HIDDEN, FLAG_INVERSE, FLAG_ITALIC,
    FLAG_STRIKETHROUGH, FLAG_UNDERCURL, FLAG_UNDERLINE, LinkRange, MOD_ALT, MOD_CTRL, MOD_SHIFT,
    MOD_SUPER, RgbColor, TermColor, TermCursor, TermLine, TermSelectionRange, TermSpan,
    TermViewportPatch,
};
pub use ui_contract::{MAX_UI_CONTRACT_PERMISSIONS, UiContractPermissions, UiPermissionTable};
pub use ui_state::{
    UiState, UiStateFrame, UiStatePatch, UiStatePatchField, UiStateProjection, UiStateRegistrar,
    UiStateSet,
};
pub use url_presentation::{UrlPresentation, UrlPresentationEdit};
pub use vmux_macro::{
    agent, bidirectional_event, contract, host_event, service_message, string_id, ui_event,
    ui_event_variants, ui_state, ui_state_patch, variant_names,
};

extern crate self as vmux_api;

pub mod address;
pub mod annotation;
pub mod avatar;
pub mod bin_event;
pub mod bookmark;
pub mod browser;
pub mod chat;
mod command;
pub mod command_bar;
pub mod composer;
pub mod control;
pub mod deep_link;
pub mod editor;
pub mod error;
pub mod extension;
pub mod flag;
pub mod fs;
pub mod git;
pub mod icon;
pub mod input;
pub mod inspect;
pub mod json;
pub mod json_schema;
mod json_schema_type;
pub mod knowledge;
pub mod layout;
pub mod lsp;
pub mod mcp;
pub mod media;
pub mod open_target;
#[cfg(feature = "bevy")]
pub mod page;
pub mod page_location;
pub mod page_metadata;
pub mod process_id;
pub mod project;
pub mod prompt_media;
pub mod protocol;
pub mod remote;
pub mod route;
mod secret;
pub mod service;
pub mod session;
mod session_plan;
pub mod space;
pub mod target;
pub mod team;
pub mod terminal;
pub mod terminal_keys;
pub mod theme;
mod ui_contract;
mod ui_state;
mod url_presentation;
pub mod workflow;

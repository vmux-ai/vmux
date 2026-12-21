pub use bin_event::{
    AgentRequestContract, BinEvent, HostEvent, PageReady, UiEvent, UiEventRegistrar, UiEventSet,
};
pub use fs::FileDirEntry;
pub use icon::{BuiltinIcon, PageIcon};
pub use json_schema::{JsonSchema, JsonSchemaType};
#[cfg(feature = "bevy")]
pub use page::UiEventPermissions;
pub use page_metadata::{PageIdentity, PageMetadata};
pub use process_id::ProcessId;
pub use project::{ProjectBranch, ProjectRow, ProjectRowKind};
pub use route::{InvalidVmuxRoute, RoutePattern, VmuxRoute};
#[cfg(feature = "product")]
pub use secret::Secret;
pub use terminal::{
    AnsiPalette, CursorShape, CursorStyle, FLAG_BLINK, FLAG_BOLD, FLAG_DASHED_UNDERLINE, FLAG_DIM,
    FLAG_DOTTED_UNDERLINE, FLAG_DOUBLE_UNDERLINE, FLAG_HIDDEN, FLAG_INVERSE, FLAG_ITALIC,
    FLAG_STRIKETHROUGH, FLAG_UNDERCURL, FLAG_UNDERLINE, LinkRange, RgbColor, TermColor, TermCursor,
    TermLine, TermSelectionRange, TermSpan,
};
pub use ui_state::{
    UiState, UiStateFrame, UiStatePatch, UiStateProjection, UiStateRegistrar, UiStateSet,
};
#[cfg(feature = "product")]
pub use vmux_macro::service_message;
pub use vmux_macro::{
    agent, bidirectional_event, contract, host_event, string_id, ui_event, ui_event_variants,
    ui_state, ui_state_patch, variant_names,
};

extern crate self as vmux_api;

pub mod address;
#[cfg(feature = "product")]
pub mod annotation;
pub mod avatar;
pub mod bin_event;
#[cfg(feature = "product")]
pub mod bookmark;
#[cfg(feature = "product")]
pub mod browser;
#[cfg(feature = "product")]
pub mod chat;
#[cfg(feature = "product")]
mod command;
#[cfg(feature = "product")]
pub mod command_bar;
#[cfg(feature = "product")]
pub mod control;
#[cfg(feature = "product")]
pub mod deep_link;
#[cfg(feature = "product")]
pub mod editor;
pub mod error;
#[cfg(feature = "product")]
pub mod extension;
pub mod fs;
pub mod git;
#[cfg(feature = "product")]
pub mod history;
pub mod icon;
pub mod input;
pub mod inspect;
pub mod json;
pub mod json_schema;
mod json_schema_type;
#[cfg(feature = "product")]
pub mod knowledge;
#[cfg(feature = "product")]
pub mod layout;
#[cfg(feature = "product")]
pub mod mcp;
pub mod media;
pub mod open_target;
#[cfg(feature = "bevy")]
pub mod page;
pub mod page_location;
pub mod page_metadata;
pub mod process_id;
pub mod project;
#[cfg(feature = "product")]
pub mod prompt_media;
#[cfg(feature = "product")]
pub mod protocol;
#[cfg(feature = "product")]
pub mod remote;
pub mod route;
#[cfg(feature = "product")]
mod secret;
#[cfg(feature = "product")]
pub mod service;
#[cfg(feature = "product")]
pub mod session;
#[cfg(feature = "product")]
mod session_plan;
#[cfg(feature = "product")]
pub mod space;
pub mod target;
#[cfg(feature = "product")]
pub mod team;
pub mod terminal;
pub mod terminal_keys;
mod ui_state;
#[cfg(feature = "product")]
pub mod vault;
#[cfg(feature = "product")]
pub mod workflow;

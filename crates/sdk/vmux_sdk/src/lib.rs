#[cfg(feature = "window")]
pub use groups::DefaultPlugins;
#[cfg(feature = "ecs")]
pub use groups::MinimalPlugins;
#[cfg(feature = "mobile")]
pub use groups::MobilePlugins;
#[cfg(any(feature = "http-server", feature = "quic-server"))]
pub use groups::ServerPlugins;

#[cfg(feature = "contracts")]
pub use vmux_api as api;
#[cfg(feature = "artifact")]
pub use vmux_artifact as artifact;
#[cfg(any(feature = "capture-screenshots", feature = "capture-recording"))]
pub use vmux_capture as capture;
#[cfg(feature = "ecs")]
pub use vmux_channel as channel;
#[cfg(feature = "ecs")]
pub use vmux_ecs as ecs;
#[cfg(feature = "clipboard")]
pub use vmux_ecs::clipboard;
#[cfg(feature = "watch")]
pub use vmux_ecs::watch;
#[cfg(feature = "feature")]
pub use vmux_feature as feature;
#[cfg(feature = "flex")]
pub use vmux_flex as flex;
#[cfg(feature = "git")]
pub use vmux_git as git;
#[cfg(feature = "http-server")]
pub use vmux_http as http;
#[cfg(any(feature = "web", feature = "ui-bridge"))]
pub use vmux_http::{
    WebConfig, WebDocument, WebPlugin, WebRequest, WebResponder, WebServer, WebSet,
};
#[cfg(feature = "ui-bridge")]
pub use vmux_http::{WebSession, WebSessionOps, WebSessionOutbox};
#[cfg(feature = "jobs")]
pub use vmux_job as job;
#[cfg(feature = "lsp")]
pub use vmux_lsp as lsp;
#[cfg(feature = "markdown")]
pub use vmux_markdown as markdown;
#[cfg(feature = "page")]
pub use vmux_page as page;
#[cfg(feature = "path")]
pub use vmux_path as path;
#[cfg(feature = "host")]
pub use vmux_profile as host;
#[cfg(feature = "project")]
pub use vmux_project as project;
#[cfg(feature = "query")]
pub use vmux_query as query;
#[cfg(feature = "quic-server")]
pub use vmux_quic as quic;
#[cfg(feature = "runner")]
pub use vmux_runner as runner;
#[cfg(feature = "store")]
pub use vmux_store as store;
#[cfg(feature = "ecs")]
pub use vmux_task as task;
#[cfg(feature = "test-harness")]
pub use vmux_test as testing;
#[cfg(feature = "ecs")]
pub use vmux_time as time;
#[cfg(feature = "transport")]
pub use vmux_transport as transport;
#[cfg(feature = "tui")]
pub use vmux_tui_dom as tui_dom;
#[cfg(feature = "ui")]
pub use vmux_ui as ui;
#[cfg(feature = "nav")]
pub use vmux_ui::nav;
#[cfg(feature = "syntax")]
pub use vmux_ui::syntax;
#[cfg(feature = "window")]
pub use vmux_window as window;
#[cfg(feature = "tray")]
pub use vmux_window::tray;
#[cfg(feature = "update")]
pub use vmux_window::update;

pub mod bevy {
    pub use bevy_app as app;
    #[cfg(feature = "ecs")]
    pub use vmux_ecs::bevy_ecs as ecs;
}

#[cfg(feature = "menu")]
pub mod menu {
    pub use vmux_macro::sdk_menu as menu;
    #[cfg(feature = "menu-native")]
    pub use vmux_menu::NativeMenuPlugin;
    pub use vmux_menu::{
        About, ContextMenu, Entry, EventQueue, EventSender, MenuAction, MenuActionPlugin, MenuBar,
        MenuPlugin, MenuSet, MenuWake, Predefined, Selected, Selection, Separator, Submenu,
        Transient, macro_support,
    };
}

#[doc(hidden)]
pub mod __private {
    pub use bevy_app;
    #[cfg(feature = "contracts")]
    pub use rkyv;
    #[cfg(feature = "contracts")]
    pub use serde;
}

mod groups;
#[cfg(feature = "jobs")]
mod platform;
pub mod prelude;
#[cfg(any(feature = "ui", feature = "widgets"))]
pub mod widgets;

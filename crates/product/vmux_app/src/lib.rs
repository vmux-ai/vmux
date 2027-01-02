#[cfg(feature = "git")]
pub use git_page::GitPlugin;
#[cfg(feature = "daemon")]
pub use host_runtime::SessionHostRuntimePlugin;
#[cfg(feature = "mobile")]
pub use mobile::VmuxMobilePlugin;
#[cfg(feature = "cli")]
pub use plugin::CliAppPlugins;
#[cfg(feature = "daemon")]
pub use plugin::DaemonAppPlugins;
#[cfg(feature = "mobile")]
pub use plugin::MobileAppPlugins;
#[cfg(feature = "ecs")]
pub use plugin::VmuxEcsPlugin;
#[cfg(all(feature = "runtime", not(target_os = "ios")))]
pub use plugin::VmuxRuntimePlugin;
#[cfg(feature = "desktop")]
pub use plugin::{DesktopAppPlugins, Feature as AppFeature};
#[cfg(feature = "cli")]
pub use tool::VmuxToolPlugin;
#[cfg(feature = "account")]
pub use vmux_account as account;
#[cfg(any(feature = "acp", feature = "acp-approvals"))]
pub use vmux_agent as acp;
#[cfg(feature = "contracts")]
pub use vmux_api as api;
#[cfg(any(feature = "bookmark", feature = "bookmark-core"))]
pub use vmux_bookmark as bookmark;
#[cfg(any(feature = "command", feature = "command-core"))]
pub use vmux_command as command;
#[cfg(any(feature = "container", feature = "container-core"))]
pub use vmux_container as container;
#[cfg(feature = "ecs")]
pub use vmux_contract as contract;
#[cfg(feature = "desktop")]
pub use vmux_contract::knowledge::ExpandedKnowledgeDirs;
#[cfg(feature = "ecs")]
pub use vmux_ecs as ecs;
#[cfg(feature = "runner")]
pub use vmux_ecs::runner;
#[cfg(feature = "explorer")]
pub use vmux_explorer as explorer;
#[cfg(any(feature = "extension-core", feature = "extension"))]
pub use vmux_extension as extension;
#[cfg(feature = "flex")]
pub use vmux_flex as flex;
#[cfg(any(feature = "gallery", feature = "gallery-core"))]
pub use vmux_gallery as gallery;
#[cfg(any(feature = "git", feature = "git-core"))]
pub use vmux_git as git;
#[cfg(any(feature = "history", feature = "history-core"))]
pub use vmux_history as history;
#[cfg(feature = "http-server")]
pub use vmux_http as http;
#[cfg(feature = "capture")]
pub use vmux_input as input;
#[cfg(feature = "inspect")]
pub use vmux_inspect as inspect;
#[cfg(any(feature = "inspector", feature = "inspector-core"))]
pub use vmux_inspector as inspector;
#[cfg(feature = "jobs")]
pub use vmux_job as job;
#[cfg(any(feature = "knowledge", feature = "knowledge-core"))]
pub use vmux_knowledge as knowledge;
#[cfg(feature = "layout")]
pub use vmux_layout as layout;
#[cfg(feature = "lsp")]
pub use vmux_lsp as lsp;
#[cfg(feature = "manifest")]
pub use vmux_manifest as feature;
#[cfg(feature = "manifest")]
pub use vmux_manifest::manifest;
#[cfg(feature = "page")]
pub use vmux_page as page;
#[cfg(feature = "host")]
pub use vmux_profile as host;
#[cfg(feature = "project")]
pub use vmux_project as project;
#[cfg(any(feature = "remote", feature = "remote-core"))]
pub use vmux_remote as remote;
#[cfg(any(feature = "service", feature = "service-core"))]
pub use vmux_service as service;
#[cfg(any(feature = "session", feature = "session-core"))]
pub use vmux_session as session;
#[cfg(any(feature = "setting", feature = "setting-core"))]
pub use vmux_setting as setting;
#[cfg(feature = "layout-runtime")]
pub use vmux_shell as shell;
#[cfg(any(feature = "simulator", feature = "simulator-core"))]
pub use vmux_simulator as simulator;
#[cfg(feature = "space")]
pub use vmux_space as space;
#[cfg(feature = "store")]
pub use vmux_store as store;
#[cfg(any(feature = "team", feature = "team-core"))]
pub use vmux_team as team;
#[cfg(feature = "terminal")]
pub use vmux_terminal as terminal;
#[cfg(feature = "test-harness")]
pub use vmux_test as testing;
#[cfg(feature = "quic-server")]
pub use vmux_transport::quic::server as quic;
#[cfg(feature = "ui")]
pub use vmux_ui as ui;
#[cfg(any(feature = "vault", feature = "vault-core"))]
pub use vmux_vault as vault;
#[cfg(feature = "window")]
pub use vmux_window as window;

pub mod bevy {
    pub use bevy_app as app;
    #[cfg(feature = "ecs")]
    pub use vmux_ecs::bevy_ecs as ecs;
}

#[cfg(feature = "desktop")]
mod container_page;
#[cfg(feature = "desktop")]
mod features_page;
#[cfg(feature = "desktop")]
mod flags_section;
#[cfg(feature = "desktop")]
mod gallery_page;
#[cfg(feature = "git")]
mod git_page;
#[cfg(feature = "daemon")]
mod host_runtime;
#[cfg(feature = "inspect")]
mod inspect_probe;
#[cfg(feature = "desktop")]
mod inspector_page;
#[cfg(feature = "desktop")]
mod knowledge_page;
#[cfg(feature = "desktop")]
mod projects_page;
#[cfg(feature = "desktop")]
mod setting_page;
#[cfg(feature = "desktop")]
mod shortcut_page;
#[cfg(feature = "desktop")]
mod simulator_page;
#[cfg(feature = "desktop")]
mod tools_page;
#[cfg(feature = "desktop")]
mod vault_page;
#[cfg(feature = "desktop")]
mod workflow_page;
#[cfg(feature = "menu")]
pub mod menu {
    pub use vmux_macro::menu;
    #[cfg(feature = "menu-native")]
    pub use vmux_window::menu::NativeMenuPlugin;
    pub use vmux_window::menu::{
        About, ContextMenu, Entry, EventQueue, EventSender, MenuActionPlugin, MenuBar, MenuPlugin,
        MenuSet, MenuWake, Predefined, Selected, Selection, Separator, Submenu, Transient,
        macro_support,
    };
}
#[cfg(feature = "mobile")]
mod mobile;
mod plugin;
pub mod prelude;
#[cfg(all(feature = "runtime", not(target_os = "ios")))]
mod runtime;
#[cfg(feature = "cli")]
mod tool;

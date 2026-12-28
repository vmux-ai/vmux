#[cfg(feature = "window")]
pub use desktop::{DesktopConfig, DesktopPlugin};
#[cfg(feature = "ecs")]
pub use groups::MinimalPlugins;
#[cfg(feature = "mobile")]
pub use groups::MobilePlugins;
#[cfg(any(feature = "http-server", feature = "quic-server"))]
pub use groups::ServerPlugins;
#[cfg(feature = "window")]
pub use groups::{DefaultPlugins, WindowPlugins};
#[cfg(feature = "ecs")]
pub use prelude::{EcsComponent, EcsData, EcsKey, EcsResource, EcsValue};

#[cfg(feature = "contracts")]
pub use vmux_api as api;
#[cfg(any(feature = "capture-screenshots", feature = "capture-recording"))]
pub use vmux_capture as capture;
#[cfg(feature = "ecs")]
pub use vmux_channel as channel;
#[cfg(feature = "db")]
pub use vmux_db as db;
#[cfg(feature = "deeplink")]
pub use vmux_deeplink as deeplink;
#[cfg(feature = "diff")]
pub use vmux_diff as diff;
#[cfg(feature = "typegen")]
pub use vmux_dx::typegen;
#[cfg(feature = "ecs")]
pub use vmux_ecs as ecs;
#[cfg(feature = "clipboard")]
pub use vmux_ecs::clipboard;
#[cfg(feature = "watch")]
pub use vmux_ecs::watch;
#[cfg(feature = "feature")]
pub use vmux_feature as feature;
#[cfg(feature = "flag")]
pub use vmux_flag as flag;
#[cfg(feature = "flex")]
pub use vmux_flex as flex;
#[cfg(feature = "git")]
pub use vmux_git as git;
#[cfg(feature = "http-server")]
pub use vmux_http as http;
#[cfg(feature = "ui-bridge")]
pub use vmux_http::{
    AllowedWebHost, WebSession, WebSessionConfig, WebSessionOutbox, WebSessionPlugin, WebSessionSet,
};
#[cfg(feature = "inspect")]
pub use vmux_inspect as inspect;
#[cfg(feature = "jobs")]
pub use vmux_job as job;
#[cfg(feature = "lsp")]
pub use vmux_lsp as lsp;
#[cfg(feature = "markdown")]
pub use vmux_markdown as markdown;
#[cfg(any(
    feature = "os",
    feature = "acl",
    feature = "artifact",
    feature = "autostart",
    feature = "crash",
    feature = "notify",
    feature = "power",
    feature = "shell",
    feature = "update"
))]
pub use vmux_os as os;
#[cfg(feature = "acl")]
pub use vmux_os::acl;
#[cfg(feature = "autostart")]
pub use vmux_os::autostart;
#[cfg(feature = "crash")]
pub use vmux_os::crash;
#[cfg(feature = "artifact")]
pub use vmux_os::installer as artifact;
#[cfg(feature = "notify")]
pub use vmux_os::notify;
#[cfg(feature = "power")]
pub use vmux_os::power;
#[cfg(feature = "shell")]
pub use vmux_os::shell;
#[cfg(feature = "update")]
pub use vmux_os::update;
#[cfg(feature = "page")]
pub use vmux_page as page;
#[cfg(feature = "bridge")]
pub use vmux_page::bridge;
#[cfg(feature = "webview")]
pub use vmux_page::webview;
#[cfg(feature = "path")]
pub use vmux_path as path;
#[cfg(feature = "host")]
pub use vmux_profile as host;
#[cfg(feature = "host")]
pub use vmux_profile as profile;
#[cfg(feature = "project")]
pub use vmux_project as project;
#[cfg(feature = "query")]
pub use vmux_query as query;
#[cfg(feature = "runner")]
pub use vmux_runner as runner;
#[cfg(feature = "secret")]
pub use vmux_secret as secret;
#[cfg(feature = "store")]
pub use vmux_store as store;
#[cfg(feature = "syntax")]
pub use vmux_syntax as syntax;
#[cfg(feature = "test-harness")]
pub use vmux_test as test;
#[cfg(feature = "test-harness")]
pub use vmux_test as testing;
#[cfg(feature = "ecs")]
pub use vmux_time as time;
#[cfg(feature = "transport")]
pub use vmux_transport as transport;
#[cfg(feature = "quic-server")]
pub use vmux_transport::quic::server as quic;
#[cfg(feature = "ui")]
pub use vmux_ui as ui;
#[cfg(feature = "nav")]
pub use vmux_ui::nav;
#[cfg(feature = "tui")]
pub use vmux_ui::tui;
#[cfg(feature = "window")]
pub use vmux_window as window;
#[cfg(feature = "dialog")]
pub use vmux_window::dialog;
#[cfg(feature = "display")]
pub use vmux_window::display;
#[cfg(feature = "hotkey")]
pub use vmux_window::hotkey;
#[cfg(feature = "tray")]
pub use vmux_window::tray;
#[cfg(feature = "workflow")]
pub use vmux_workflow as workflow;
#[cfg(any(feature = "web", feature = "ui-bridge"))]
pub use web::{WebConfig, WebDocument, WebPlugin, WebRequest, WebResponder, WebServer, WebSet};

#[cfg(feature = "ecs")]
pub mod task {
    #[cfg(feature = "jobs")]
    pub use vmux_job::{
        BlockingPool, BlockingPools, BlockingRuntime, BlockingSubmit, BlockingTask,
        BlockingTaskError, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning,
        CancelBlockingGroup, CancelToken, CancellationGroup, JobCapture, JobSet, JobWake,
        JobsPlugin, Lane, SpawnError, blocking, process,
    };
    pub use vmux_task::{
        AsyncTask, IoTask, IoTaskPlugin, IoTaskSet, TaskApply, TaskError, TaskFailure, TaskOutcome,
        TaskPlugin, TaskSet, TaskState, TaskToken, TaskWake, TaskWaker,
    };
}

pub mod bevy {
    pub use bevy_app as app;
    #[cfg(feature = "ecs")]
    pub use vmux_ecs::bevy_ecs as ecs;
}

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

#[doc(hidden)]
pub mod __private {
    pub use bevy_app;
    #[cfg(feature = "contracts")]
    pub use rkyv;
    #[cfg(feature = "contracts")]
    pub use serde;
}

#[cfg(feature = "window")]
mod desktop;
mod groups;
#[cfg(feature = "jobs")]
mod platform;
pub mod prelude;
#[cfg(all(feature = "ecs", feature = "store"))]
mod store_schedule;
#[cfg(any(feature = "web", feature = "ui-bridge"))]
mod web;
#[cfg(any(feature = "ui", feature = "widgets"))]
pub mod widgets;

#[cfg(all(
    test,
    feature = "dialog",
    feature = "display",
    feature = "hotkey",
    feature = "jobs",
    feature = "shell",
    feature = "flag",
    feature = "webview",
    feature = "inspect",
    feature = "window"
))]
mod tests {
    use crate::prelude::*;

    #[test]
    fn wave_a_sdk_plugins_are_reexported_and_compose_cleanly() {
        let mut app = App::new();
        app.insert_resource(DialogBackend::Test)
            .insert_resource(DisplayBackend::Scripted(Vec::new()))
            .insert_resource(HotkeyBackend::Headless)
            .insert_resource(ShellBackend::DryRun)
            .add_plugins((
                MinimalPlugins,
                JobsPlugin,
                DialogPlugin,
                DisplayPlugin,
                HotkeyPlugin,
                ShellPlugin,
                FlagPlugin,
                WebviewPlugin,
                InspectOverlayPlugin,
                WindowStatePlugin,
                WindowFileDropPlugin,
            ));
        app.update();

        assert!(app.is_plugin_added::<crate::dialog::DialogPlugin>());
        assert!(app.is_plugin_added::<crate::display::DisplayPlugin>());
        assert!(app.is_plugin_added::<crate::hotkey::HotkeyPlugin>());
        assert!(app.is_plugin_added::<crate::shell::ShellPlugin>());
        assert!(app.is_plugin_added::<crate::flag::FlagPlugin>());
        assert!(app.is_plugin_added::<crate::webview::WebviewPlugin>());
        assert!(app.is_plugin_added::<crate::inspect::InspectOverlayPlugin>());
        assert!(app.is_plugin_added::<crate::window::WindowStatePlugin>());
        assert!(app.is_plugin_added::<crate::window::WindowFileDropPlugin>());
    }
}

#[cfg(all(
    test,
    feature = "power",
    feature = "acl",
    feature = "crash",
    feature = "autostart",
    feature = "update",
    feature = "notify",
    feature = "tray",
    feature = "bridge",
    feature = "typegen"
))]
mod wave_b_tests {
    use crate::prelude::*;

    #[test]
    fn wave_b_sdk_plugins_are_reexported_and_compose_cleanly() {
        let mut app = App::new();
        app.insert_resource(MockPowerBackend::default())
            .insert_resource(AutostartBackend {
                kind: AutostartBackendKind::Memory,
                ..Default::default()
            })
            .insert_resource(NotificationBackend::DryRun)
            .insert_resource(TrayBackend::Headless)
            .insert_resource(BridgeBackend::Scripted)
            .add_plugins((
                MinimalPlugins,
                JobsPlugin,
                PowerPlugin,
                AclPlugin,
                CrashPlugin,
                AutostartPlugin,
                UpdatePlugin,
                NotifyPlugin,
                TrayPlugin,
                BridgePlugin,
            ));
        app.update();

        assert!(app.is_plugin_added::<crate::power::PowerPlugin>());
        assert!(app.is_plugin_added::<crate::acl::AclPlugin>());
        assert!(app.is_plugin_added::<crate::crash::CrashPlugin>());
        assert!(app.is_plugin_added::<crate::autostart::AutostartPlugin>());
        assert!(app.is_plugin_added::<crate::update::UpdatePlugin>());
        assert!(app.is_plugin_added::<crate::notify::NotifyPlugin>());
        assert!(app.is_plugin_added::<crate::tray::TrayPlugin>());
        assert!(app.is_plugin_added::<crate::bridge::BridgePlugin>());

        let generated = TypeScriptModule::try_from(
            r#"
            #[vmux_api::ui_state(Default)]
            pub struct CounterState {
                pub value: u32,
            }
            "#,
        )
        .expect("typegen emits TypeScript module");
        assert!(generated.content.contains("export interface CounterState"));
    }
}

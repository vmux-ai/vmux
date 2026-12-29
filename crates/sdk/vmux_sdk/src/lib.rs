#[cfg(feature = "window")]
pub use desktop::{DesktopConfig, DesktopPlugin};
#[cfg(feature = "ecs")]
pub use groups::MinimalPlugins;
#[cfg(feature = "mobile")]
pub use groups::MobilePlugins;
#[cfg(any(feature = "http", feature = "transport"))]
pub use groups::ServerPlugins;
#[cfg(feature = "window")]
pub use groups::{DefaultPlugins, WindowPlugins};
#[cfg(feature = "ecs")]
pub use prelude::{EcsComponent, EcsData, EcsKey, EcsResource, EcsValue};

#[cfg(feature = "ecs")]
pub use vmux_channel as channel;
#[cfg(feature = "db")]
pub use vmux_db as db;
#[cfg(feature = "deeplink")]
pub use vmux_deeplink as deeplink;
#[cfg(feature = "ecs")]
pub use vmux_ecs as ecs;
#[cfg(feature = "desktop")]
pub use vmux_ecs::clipboard;
#[cfg(feature = "desktop")]
pub use vmux_ecs::watch;
#[cfg(feature = "http")]
pub use vmux_http as http;
#[cfg(all(feature = "http", not(any(feature = "page", feature = "ui"))))]
pub use vmux_http::api;
#[cfg(feature = "http")]
pub use vmux_http::{
    AllowedWebHost, WebSession, WebSessionConfig, WebSessionOutbox, WebSessionPlugin, WebSessionSet,
};
#[cfg(feature = "jobs")]
pub use vmux_job as job;
#[cfg(feature = "os")]
pub use vmux_os as os;
#[cfg(feature = "page")]
pub use vmux_page as page;
#[cfg(feature = "page")]
pub use vmux_page::api;
#[cfg(feature = "query")]
pub use vmux_query as query;
#[cfg(any(
    feature = "window",
    feature = "web",
    feature = "tui",
    feature = "server"
))]
pub use vmux_runner as runner;
#[cfg(feature = "secret")]
pub use vmux_secret as secret;
#[cfg(feature = "store")]
pub use vmux_store as store;
#[cfg(feature = "test")]
pub use vmux_test as test;
#[cfg(all(
    feature = "test",
    not(any(feature = "page", feature = "ui", feature = "http"))
))]
pub use vmux_test::api;
#[cfg(feature = "ecs")]
pub use vmux_time as time;
#[cfg(feature = "transport")]
pub use vmux_transport as transport;
#[cfg(feature = "transport")]
pub use vmux_transport::quic::server as quic;
#[cfg(feature = "ui")]
pub use vmux_ui as ui;
#[cfg(all(feature = "ui", not(feature = "page")))]
pub use vmux_ui::api;
#[cfg(feature = "tui")]
pub use vmux_ui::tui;
#[cfg(feature = "window")]
pub use vmux_window as window;
#[cfg(feature = "http")]
pub use web::{WebConfig, WebDocument, WebPlugin, WebRequest, WebServer, WebSet};

#[cfg(feature = "ecs")]
pub mod task {
    #[cfg(feature = "jobs")]
    pub use vmux_job::{
        BlockingPool, BlockingPools, BlockingRuntime, BlockingTask, BlockingTaskAttempt,
        BlockingTaskError, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning,
        BlockingTaskSpawned, CancelBlockingGroup, CancelToken, CancellationGroup, Capture, JobSet,
        JobWake, JobsPlugin, Lane, SpawnError, blocking, process,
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

#[cfg(feature = "window")]
pub mod menu {
    pub use vmux_macro::menu;
    #[cfg(feature = "desktop")]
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
    #[cfg(any(feature = "ui", feature = "page", feature = "http", feature = "test"))]
    pub use rkyv;
    #[cfg(any(feature = "ui", feature = "page", feature = "http", feature = "test"))]
    pub use serde;
}

#[cfg(feature = "window")]
mod desktop;
mod groups;
pub mod prelude;
#[cfg(all(feature = "ecs", feature = "store"))]
mod store_schedule;
#[cfg(feature = "http")]
mod web;
#[cfg(feature = "ui")]
pub mod widgets;

#[cfg(all(
    test,
    feature = "desktop",
    feature = "os",
    feature = "db",
    feature = "secret",
    feature = "deeplink"
))]
mod tests {
    use crate::os::acl::AclPlugin;
    use crate::os::autostart::{AutostartBackend, AutostartBackendKind, AutostartPlugin};
    use crate::os::crash::CrashPlugin;
    use crate::os::notify::{NotificationBackend, NotifyPlugin};
    use crate::os::power::{MockPowerBackend, PowerPlugin};
    use crate::os::shell::{ShellBackend, ShellPlugin};
    use crate::os::update::UpdatePlugin;
    use crate::prelude::*;
    use crate::window::dialog::{DialogBackend, DialogPlugin};
    use crate::window::display::{DisplayBackend, DisplayPlugin};
    use crate::window::hotkey::{HotkeyBackend, HotkeyPlugin};
    use crate::window::tray::{TrayBackend, TrayPlugin};
    use crate::window::{WindowFileDropPlugin, WindowStatePlugin};

    #[test]
    fn core_sdk_plugins_compose_cleanly() {
        let mut app = App::new();
        app.insert_resource(DialogBackend::Test)
            .insert_resource(DisplayBackend::Scripted(Vec::new()))
            .insert_resource(HotkeyBackend::Headless)
            .insert_resource(TrayBackend::Headless)
            .insert_resource(ShellBackend::DryRun)
            .insert_resource(MockPowerBackend::default())
            .insert_resource(AutostartBackend {
                kind: AutostartBackendKind::Memory,
                ..Default::default()
            })
            .insert_resource(NotificationBackend::DryRun)
            .add_plugins((
                MinimalPlugins,
                JobsPlugin,
                DbPlugin,
                SecretPlugin::memory(),
                DeepLinkPlugin::default(),
                DialogPlugin,
                DisplayPlugin,
                HotkeyPlugin,
                TrayPlugin,
                WindowStatePlugin,
                WindowFileDropPlugin,
            ))
            .add_plugins((
                PowerPlugin,
                AclPlugin,
                CrashPlugin,
                AutostartPlugin,
                UpdatePlugin,
                NotifyPlugin,
                ShellPlugin,
            ));
        app.update();

        assert!(app.is_plugin_added::<DbPlugin>());
        assert!(app.is_plugin_added::<SecretPlugin>());
        assert!(app.is_plugin_added::<DeepLinkPlugin>());
        assert!(app.is_plugin_added::<DialogPlugin>());
        assert!(app.is_plugin_added::<DisplayPlugin>());
        assert!(app.is_plugin_added::<HotkeyPlugin>());
        assert!(app.is_plugin_added::<TrayPlugin>());
        assert!(app.is_plugin_added::<PowerPlugin>());
        assert!(app.is_plugin_added::<AclPlugin>());
        assert!(app.is_plugin_added::<CrashPlugin>());
        assert!(app.is_plugin_added::<AutostartPlugin>());
        assert!(app.is_plugin_added::<UpdatePlugin>());
        assert!(app.is_plugin_added::<NotifyPlugin>());
        assert!(app.is_plugin_added::<ShellPlugin>());
    }
}

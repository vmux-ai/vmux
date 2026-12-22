use std::time::Duration;

use bevy::prelude::*;
use bevy::winit::{EventLoopProxyWrapper, WINIT_WINDOWS, WinitUserEvent};
use bevy_cef::prelude::early_exit_if_subprocess;
use vmux_window::dialog::{
    DialogButtons, DialogLevel, MessageDialogRequest, show_blocking_message,
};

use crate::launch::{AppIdentityConfig, CefLayoutQuery, DesktopRuntimeConfig};
use crate::platform::{DesktopEntry, DesktopPlatform};
use crate::window::DesktopWindow;

pub struct Host;

impl DesktopEntry for Host {
    fn before_panic_hook() {}

    fn after_panic_hook() {
        early_exit_if_subprocess();
    }
}

impl DesktopPlatform for Host {
    const MIN_FOREGROUND_CEF_WAKE_INTERVAL: Duration = Duration::from_nanos(33_333_333);
    const STARTS_HIDDEN_FOR_NATIVE_GLASS: bool = false;

    fn background_enabled() -> bool {
        DesktopWindow::background_enabled_for(std::env::var("VMUX_BACKGROUND").ok().as_deref())
    }

    fn window_app_id() -> Option<String> {
        let identity = AppIdentityConfig {
            override_id: std::env::var("VMUX_APP_ID").ok(),
            profile_id: None,
        };
        Some(identity.linux_app_id())
    }

    fn focus_window(window_entity: Entity) -> bool {
        WINIT_WINDOWS.with_borrow(|native| {
            let Some(winit_window) = native.get_window(window_entity) else {
                return false;
            };
            winit_window.set_minimized(false);
            winit_window.focus_window();
            true
        })
    }

    fn prompt_media_permission(
        title: &str,
        description: &str,
        _allow_label: &str,
        _block_label: &str,
        _symbol: &str,
    ) -> Option<bool> {
        let request = MessageDialogRequest::new(title, description)
            .level(DialogLevel::Info)
            .buttons(DialogButtons::YesNo);
        Some(show_blocking_message(request))
    }
}

pub struct DesktopPlatformPlugin;

impl Plugin for DesktopPlatformPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<AppExit>()
            .add_systems(Startup, (configure, ApplyDeferred, log_runtime).chain())
            .add_systems(Update, sync_window_app_id)
            .add_systems(Last, wake_on_exit.run_if(on_message::<AppExit>));
    }
}

fn configure(mut commands: Commands) {
    let identity = AppIdentityConfig {
        override_id: std::env::var("VMUX_APP_ID").ok(),
        profile_id: None,
    };
    let query = CefLayoutQuery {
        exe_path: std::env::current_exe().ok(),
        cef_path_env: std::env::var("CEF_PATH").ok(),
        ld_library_path: std::env::var("LD_LIBRARY_PATH").ok(),
        xdg_data_home: std::env::var("XDG_DATA_HOME").ok(),
        home: std::env::var("HOME").ok(),
        arch: std::env::consts::ARCH.to_string(),
        ..Default::default()
    };
    let layout = query.resolve_linux(|path| path.is_file());
    commands.insert_resource(DesktopRuntimeConfig {
        app_id: identity.linux_app_id(),
        cef_runtime_dir: layout.runtime_dir,
        cef_subprocess_exe: layout.subprocess_exe,
        cef_library_search_paths: layout.library_search_paths,
    });
}

fn log_runtime(config: Res<DesktopRuntimeConfig>) {
    bevy::log::debug!(
        app_id = %config.app_id,
        cef_runtime_dir = ?config.cef_runtime_dir,
        cef_subprocess_exe = ?config.cef_subprocess_exe,
        "linux desktop platform initialized"
    );
}

fn sync_window_app_id(
    config: Option<Res<DesktopRuntimeConfig>>,
    mut windows: Query<&mut Window, Added<Window>>,
) {
    let Some(config) = config else {
        return;
    };
    for mut window in &mut windows {
        if window.name.is_none() {
            window.name = Some(config.app_id.clone());
        }
    }
}

fn wake_on_exit(proxy: Option<Res<EventLoopProxyWrapper>>) {
    if let Some(proxy) = proxy {
        let _ = (**proxy).send_event(WinitUserEvent::WakeUp);
    }
}

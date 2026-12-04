#![allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::new_ret_no_self
)]

use bevy::prelude::*;
use vmux_desktop_host::{DesktopHostIdentity, WakePolicy};

use crate::plugin::DesktopPluginGroup;

#[cfg(test)]
mod archive_tests;
#[cfg(any(feature = "recording", feature = "screenshots"))]
mod capture;
#[cfg(any(
    not(feature = "recording"),
    not(feature = "screenshots"),
    not(feature = "updater")
))]
mod disabled_features;
#[cfg(feature = "tray")]
mod driver;
mod plugin;
#[cfg(feature = "tray")]
mod tray;
#[cfg(feature = "updater")]
pub mod updater;

pub struct VmuxPlugin;

impl Plugin for VmuxPlugin {
    fn build(&self, app: &mut App) {
        let identity = Self::identity();
        let window_plugin = identity.window_plugin();
        let winit_settings = WakePolicy::foreground(false, false);
        app.insert_resource(identity)
            .insert_resource(winit_settings)
            .add_plugins((
                DefaultPlugins.set(window_plugin).set(bevy::log::LogPlugin {
                    filter: "bevy_camera_controller=warn,dioxus_document=off".into(),
                    custom_layer: vmux_window::diagnostics::LogForward::file_layer,
                    fmt_layer: vmux_window::diagnostics::LogForward::stderr_layer,
                    ..default()
                }),
                vmux_app::VmuxPlugin::builder().desktop().build(),
                DesktopPluginGroup,
            ));
    }
}

impl VmuxPlugin {
    fn identity() -> DesktopHostIdentity {
        let version = match env!("VMUX_BUILD_PROFILE") {
            "local" | "dev" => {
                format!("v{} ({})", env!("CARGO_PKG_VERSION"), env!("VMUX_GIT_HASH"))
            }
            _ => format!("v{}", env!("CARGO_PKG_VERSION")),
        };
        DesktopHostIdentity::new(env!("VMUX_BUILD_TITLE"), version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::schedule::{ScheduleLabel, Schedules};

    fn cef_create_probe() {}

    #[test]
    fn desktop_feature_update_schedule_is_acyclic() {
        for feature_flags in [false, true] {
            let mut app = App::new();
            app.add_plugins(DefaultPlugins.build().disable::<bevy::winit::WinitPlugin>())
                .add_plugins(bevy_cef::prelude::IpcPlugin)
                .add_plugins(
                    vmux_app::VmuxPlugin::builder()
                        .gallery(true)
                        .input(true)
                        .simulator(true)
                        .shortcut(true)
                        .feature_flags(feature_flags)
                        .build(),
                )
                .add_message::<vmux_desktop_host::HideAllWindowsRequest>()
                .add_plugins(vmux_desktop_host::WindowPlugin);
            vmux_browser::BrowserPlugin::configure_schedule(&mut app).add_systems(
                Update,
                cef_create_probe.in_set(bevy_cef::prelude::CefSystems::CreateAndResize),
            );
            let mut schedules = app.world_mut().remove_resource::<Schedules>().unwrap();
            let mut schedule = schedules.remove(Update).unwrap();

            let initialized = schedule.initialize(app.world_mut());
            assert!(
                initialized.is_ok(),
                "desktop update schedule must be acyclic (feature_flags={feature_flags}): {:?}",
                initialized.err()
            );
        }
    }

    #[test]
    fn desktop_profile_composes_without_duplicate_plugin_panics() {
        for feature_flags in [false, true] {
            let mut app = App::new();
            app.add_plugins(
                DefaultPlugins
                    .build()
                    .disable::<bevy::winit::WinitPlugin>()
                    .disable::<bevy::log::LogPlugin>(),
            )
            .add_plugins(bevy_cef::prelude::IpcPlugin)
            .add_plugins(
                vmux_app::VmuxPlugin::builder()
                    .desktop()
                    .browser(false)
                    .feature_flags(feature_flags)
                    .build(),
            )
            .add_plugins(DesktopPluginGroup);
            assert!(app.is_plugin_added::<vmux_acp::AcpPlugin>());
            assert!(app.is_plugin_added::<vmux_tool::ToolPlugin>());
            assert!(app.is_plugin_added::<vmux_tool::McpRegistryPlugin>());
            let mut schedules = app.world_mut().remove_resource::<Schedules>().unwrap();
            for label in [
                PreStartup.intern(),
                Startup.intern(),
                First.intern(),
                PreUpdate.intern(),
                Update.intern(),
                PostUpdate.intern(),
                Last.intern(),
            ] {
                if let Some(mut schedule) = schedules.remove(label) {
                    let initialized = schedule.initialize(app.world_mut());
                    assert!(
                        initialized.is_ok(),
                        "desktop schedule {label:?} must initialize cleanly (feature_flags={feature_flags}): {:?}",
                        initialized.err()
                    );
                }
            }
        }
    }
}

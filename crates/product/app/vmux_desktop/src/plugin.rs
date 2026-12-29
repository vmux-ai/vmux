use bevy_app::PluginGroupBuilder;
use bevy_app::prelude::*;
#[cfg(feature = "native-notifications")]
use vmux_window::notify::NotificationPlugin;

pub struct DesktopPluginGroup;

impl PluginGroup for DesktopPluginGroup {
    fn build(self) -> PluginGroupBuilder {
        let mut builder = PluginGroupBuilder::start::<Self>()
            .add(vmux_runner::TokioRuntimePlugin::default())
            .add(crate::bookmark_defaults::BookmarkDefaultsSyncPlugin)
            .add(crate::window::WindowPlugin)
            .add(crate::boot_status::BootStatusPlugin)
            .add(crate::deep_link::DeepLinkPlugin)
            .add(crate::runtime::RuntimePlugin)
            .add(crate::permission::PermissionsPlugin)
            .add(crate::os_menu::OsMenuPlugin)
            .add(crate::relaunch::RelaunchPlugin)
            .add(crate::sdk_host::DesktopSdkHostPlugin)
            .add(crate::platform::DesktopPlatformPlugin)
            .add(crate::platform::SurfacePlatformPlugin)
            .add(vmux_tui::TuiWindowPlugin);

        #[cfg(feature = "native-notifications")]
        {
            builder = builder.add(NotificationPlugin::default());
        }

        #[cfg(any(feature = "screenshots", feature = "recording"))]
        {
            builder = builder.add(crate::capture::CapturePlugin);
        }

        #[cfg(feature = "updater")]
        {
            builder = builder.add(crate::updater::UpdatePlugin::default());
        }

        #[cfg(any(
            not(feature = "recording"),
            not(feature = "screenshots"),
            not(feature = "updater")
        ))]
        {
            builder = builder.add(crate::disabled_features::DisabledFeaturesPlugin);
        }

        #[cfg(feature = "tray")]
        {
            builder = builder.add(crate::tray::TrayPlugin);
        }

        builder
    }
}

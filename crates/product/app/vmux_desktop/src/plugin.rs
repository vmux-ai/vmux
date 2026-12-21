use bevy::app::PluginGroupBuilder;
use bevy::prelude::*;

pub struct DesktopPluginGroup;

impl PluginGroup for DesktopPluginGroup {
    fn build(self) -> PluginGroupBuilder {
        #[allow(unused_mut)]
        let mut builder = PluginGroupBuilder::start::<Self>()
            .add(vmux_runner::TokioRuntimePlugin::default())
            .add(crate::window::WindowPlugin)
            .add(crate::boot_status::BootStatusPlugin)
            .add(crate::deep_link::DeepLinkPlugin)
            .add(crate::runtime::RuntimePlugin)
            .add(crate::permission::PermissionsPlugin)
            .add(crate::os_menu::OsMenuPlugin)
            .add(crate::relaunch::RelaunchPlugin)
            .add(vmux_tui::TuiWindowPlugin);

        #[cfg(all(target_os = "macos", feature = "native-glass"))]
        {
            builder = builder
                .add(crate::glass::GlassPlugin)
                .add(crate::splash::SplashPlugin);
        }

        #[cfg(feature = "native-notifications")]
        {
            builder = builder.add(vmux_window::notify::NotificationPlugin::default());
        }

        #[cfg(any(feature = "screenshots", feature = "recording"))]
        {
            builder = builder.add(crate::capture::CapturePlugin);
        }

        #[cfg(not(feature = "screenshots"))]
        {
            builder = builder.add(crate::disabled_features::ScreenshotsDisabledPlugin);
        }

        #[cfg(not(feature = "recording"))]
        {
            builder = builder.add(crate::disabled_features::RecordingDisabledPlugin);
        }

        #[cfg(feature = "updater")]
        {
            builder = builder.add(crate::updater::UpdatePlugin::default());
        }

        #[cfg(not(feature = "updater"))]
        {
            builder = builder.add(crate::disabled_features::UpdaterDisabledPlugin);
        }

        #[cfg(feature = "tray")]
        {
            builder = builder.add(crate::tray::TrayPlugin);
        }

        builder
    }
}

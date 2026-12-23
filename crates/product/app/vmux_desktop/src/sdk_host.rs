use bevy::prelude::*;
use vmux_acl::AclPlugin;
use vmux_autostart::{AutostartConfig, AutostartPlugin};
use vmux_crash::{CrashConfig, CrashPlugin, CrashSet};
use vmux_dialog::DialogPlugin;
use vmux_display::{DisplayPlugin, DisplaySet, Displays};
use vmux_ecs::profile::CurrentProfile;
use vmux_flag::{CONTEXT_APP_VERSION, CONTEXT_BUILD_PROFILE, FlagContext, FlagPlugin};
use vmux_hotkey::{HotkeyPlugin, HotkeySet, HotkeyTriggered};
use vmux_inspect::{
    InspectOverlayPlugin, InspectOverlaySet, RefreshInspectSnapshotRequest,
    ToggleInspectOverlayRequest,
};
use vmux_notify::NotifyPlugin;
use vmux_power::PowerPlugin;
use vmux_shell::{DeepLinkReceived as ShellDeepLinkReceived, ShellPlugin, ShellSet};
use vmux_tray::TrayPlugin;
use vmux_update::{UpdateConfig, UpdatePlugin};
use vmux_window::{
    DisplayWorkArea as WindowDisplayWorkArea, WindowFileDropPlugin, WindowStatePlugin,
    WindowStateSet, WindowStateStore,
};

use crate::deep_link::{DeepLinkProcessSet, ExternalUrlOpened};

pub const INSPECT_OVERLAY_HOTKEY_ID: &str = "vmux.desktop.inspect_overlay.toggle";
pub const DESKTOP_APP_ID: &str = "ai.vmux.desktop";

pub struct DesktopSdkHostPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DesktopSdkHostSet {
    Configure,
    Bridge,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
struct DesktopDisplayWorkArea;

impl Plugin for DesktopSdkHostPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            DialogPlugin,
            DisplayPlugin,
            HotkeyPlugin,
            ShellPlugin,
            InspectOverlayPlugin,
            WindowStatePlugin,
            WindowFileDropPlugin,
            PowerPlugin,
            AclPlugin,
            CrashPlugin,
            AutostartPlugin,
            UpdatePlugin,
            NotifyPlugin,
            TrayPlugin,
        ))
        .add_message::<ExternalUrlOpened>()
        .add_systems(
            Startup,
            (seed_flag_context, seed_host_configs).in_set(DesktopSdkHostSet::Configure),
        )
        .add_systems(
            Update,
            (
                configure_window_state_store
                    .in_set(DesktopSdkHostSet::Bridge)
                    .before(WindowStateSet::Dispatch),
                configure_crash_report_dir
                    .in_set(DesktopSdkHostSet::Bridge)
                    .before(CrashSet::Dispatch),
                (sync_primary_display_work_area, ApplyDeferred)
                    .chain()
                    .in_set(DesktopSdkHostSet::Bridge)
                    .after(DisplaySet::Reconcile)
                    .before(WindowStateSet::Record),
                forward_shell_deep_links
                    .in_set(DesktopSdkHostSet::Bridge)
                    .after(ShellSet::Dispatch)
                    .before(DeepLinkProcessSet),
                toggle_inspect_overlay_hotkey
                    .in_set(DesktopSdkHostSet::Bridge)
                    .after(HotkeySet::Dispatch)
                    .before(InspectOverlaySet::Control),
            ),
        );
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<FlagPlugin>(),
            "DesktopSdkHostPlugin requires vmux_flag::FlagPlugin"
        );
    }
}

fn seed_flag_context(mut context: ResMut<FlagContext>) {
    context.attributes.insert(
        CONTEXT_APP_VERSION.to_string(),
        env!("CARGO_PKG_VERSION").to_string(),
    );
    context.attributes.insert(
        CONTEXT_BUILD_PROFILE.to_string(),
        vmux_profile::BUILD_PROFILE.to_string(),
    );
}

fn seed_host_configs(
    mut crash: ResMut<CrashConfig>,
    mut autostart: ResMut<AutostartConfig>,
    mut update: ResMut<UpdateConfig>,
) {
    if crash.app_name.is_empty() {
        crash.app_name = vmux_profile::Product::name().to_string();
    }
    if crash.app_version.is_empty() {
        crash.app_version = env!("CARGO_PKG_VERSION").to_string();
    }
    if autostart.app_id.is_empty() {
        autostart.app_id = DESKTOP_APP_ID.to_string();
    }
    if autostart.display_name.is_empty() {
        autostart.display_name = vmux_profile::Product::name().to_string();
    }
    if update.current_version.is_empty() {
        update.current_version = env!("CARGO_PKG_VERSION").to_string();
    }
}

fn configure_window_state_store(profile: CurrentProfile, mut store: ResMut<WindowStateStore>) {
    if !store.path.as_os_str().is_empty() {
        return;
    }
    if let Some(paths) = profile.paths() {
        store.path = paths.storage().window_state();
    }
}

fn configure_crash_report_dir(profile: CurrentProfile, mut crash: ResMut<CrashConfig>) {
    if !crash.report_dir.as_os_str().is_empty() {
        return;
    }
    if let Some(paths) = profile.paths() {
        crash.report_dir = paths.profile().join("crash-reports");
    }
}

fn sync_primary_display_work_area(
    displays: Displays,
    mut existing: Query<(Entity, &mut WindowDisplayWorkArea), With<DesktopDisplayWorkArea>>,
    mut commands: Commands,
) {
    let Some(primary) = displays.primary() else {
        for (entity, _) in &existing {
            commands.entity(entity).despawn();
        }
        return;
    };
    let next = WindowDisplayWorkArea {
        x: primary.work_area.x,
        y: primary.work_area.y,
        width: primary.work_area.width,
        height: primary.work_area.height,
    };
    if let Ok((_, mut area)) = existing.single_mut() {
        if *area != next {
            *area = next;
        }
        return;
    }
    for (entity, _) in &existing {
        commands.entity(entity).despawn();
    }
    commands.spawn((
        Name::new("Desktop primary display work area"),
        DesktopDisplayWorkArea,
        next,
    ));
}

fn forward_shell_deep_links(
    mut received: MessageReader<ShellDeepLinkReceived>,
    mut opened: MessageWriter<ExternalUrlOpened>,
) {
    for event in received.read() {
        opened.write(ExternalUrlOpened(event.uri.clone()));
    }
}

fn toggle_inspect_overlay_hotkey(
    mut triggered: MessageReader<HotkeyTriggered>,
    mut toggle: MessageWriter<ToggleInspectOverlayRequest>,
    mut refresh: MessageWriter<RefreshInspectSnapshotRequest>,
) {
    for event in triggered.read() {
        if event.id.0 == INSPECT_OVERLAY_HOTKEY_ID {
            toggle.write(ToggleInspectOverlayRequest);
            refresh.write(RefreshInspectSnapshotRequest);
        }
    }
}

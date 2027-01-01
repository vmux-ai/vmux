use std::collections::BTreeSet;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_app::git::{RepositoryDirectoryPickRequest, RepositoryDirectoryPicked};
use vmux_ecs::{DomainSet, OperationBundle, OperationState, OperationTarget};
use vmux_flag::{CONTEXT_APP_VERSION, CONTEXT_BUILD_PROFILE, Context, FlagPlugin};
use vmux_inspect::{
    InspectOverlayPlugin, InspectOverlaySet, RefreshInspectSnapshotRequest,
    ToggleInspectOverlayRequest,
};
use vmux_manifest::command::{Keymap, NormalizedWhen, Shortcut};
use vmux_os::acl::AclPlugin;
use vmux_os::autostart::{AutostartConfig, AutostartPlugin};
use vmux_os::crash::{CrashConfig, CrashPlugin, CrashSet};
use vmux_os::notify::NotifyPlugin;
use vmux_os::power::PowerPlugin;
use vmux_os::shell::{DeepLinkReceived as ShellDeepLinkReceived, ShellPlugin, ShellSet};
use vmux_os::update::{UpdateConfig, UpdatePlugin};
use vmux_profile::{ActiveProfileQuery, StateDirectory, Storage};
use vmux_window::dialog::{
    DialogId, DialogPlugin, DialogSet, FileDialogCompleted, OpenFileDialogRequest,
};
use vmux_window::display::{DisplayPlugin, DisplaySet, DisplayWorkArea, PrimaryDisplay};
use vmux_window::hotkey::{
    HotkeyBindingSpec, HotkeyChord, HotkeyId, HotkeyKey, HotkeyModifiers, HotkeyPlugin, HotkeySet,
    HotkeyTriggered, SyncHotkeysRequest,
};
use vmux_window::tray::TrayPlugin;
use vmux_window::{
    DisplayWorkArea as WindowDisplayWorkArea, StateStore, WindowFileDropPlugin, WindowStatePlugin,
    WindowStateSet,
};

use crate::deep_link::{DeepLinkProcessSet, ExternalUrlOpened};

pub const INSPECT_OVERLAY_HOTKEY_ID: &str = "vmux.desktop.inspect_overlay.toggle";
pub const DESKTOP_APP_ID: &str = "ai.vmux.desktop";
const GLOBAL_HOTKEY_SCOPE: &str = "global";

pub struct DesktopSdkHostPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DesktopSdkHostSet {
    Configure,
    Bridge,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
struct DesktopDisplayWorkArea;

#[derive(Component, Default)]
struct SyncedGlobalHotkeys(Option<Vec<HotkeyBindingSpec>>);

#[derive(Component)]
struct PendingGitRepositoryDialog {
    webview: Entity,
    dialog_id: DialogId,
}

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
        .add_message::<RepositoryDirectoryPickRequest>()
        .add_message::<RepositoryDirectoryPicked>()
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
                sync_global_hotkeys
                    .in_set(DesktopSdkHostSet::Bridge)
                    .after(DomainSet::Command)
                    .before(HotkeySet::Reconcile),
                toggle_inspect_overlay_hotkey
                    .in_set(DesktopSdkHostSet::Bridge)
                    .after(HotkeySet::Dispatch)
                    .before(InspectOverlaySet::Control),
                open_git_repository_picker
                    .in_set(DesktopSdkHostSet::Bridge)
                    .before(DialogSet::Admit),
                finish_git_repository_picker
                    .in_set(DesktopSdkHostSet::Bridge)
                    .after(DialogSet::Execute),
            ),
        );
        app.world_mut().spawn((
            Name::new("Synced global hotkeys"),
            SyncedGlobalHotkeys::default(),
        ));
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<FlagPlugin>(),
            "DesktopSdkHostPlugin requires vmux_flag::FlagPlugin"
        );
    }
}

fn seed_flag_context(mut contexts: Query<&mut Context>) {
    let Ok(mut context) = contexts.single_mut() else {
        return;
    };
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
    mut crashes: Query<&mut CrashConfig>,
    mut autostart: Query<&mut AutostartConfig>,
    mut update: Query<&mut UpdateConfig>,
) {
    if let Ok(mut crash) = crashes.single_mut() {
        if crash.app_name.is_empty() {
            crash.app_name = vmux_profile::Product::NAME.to_string();
        }
        if crash.app_version.is_empty() {
            crash.app_version = env!("CARGO_PKG_VERSION").to_string();
        }
    }
    if let Ok(mut autostart) = autostart.single_mut() {
        if autostart.app_id.is_empty() {
            autostart.app_id = DESKTOP_APP_ID.to_string();
        }
        if autostart.display_name.is_empty() {
            autostart.display_name = vmux_profile::Product::NAME.to_string();
        }
    }
    if let Ok(mut update) = update.single_mut()
        && update.current_version.is_empty()
    {
        update.current_version = env!("CARGO_PKG_VERSION").to_string();
    }
}

fn configure_window_state_store(
    profiles: Query<ActiveProfileQuery>,
    mut store: Query<&mut StateStore>,
) {
    let Ok(mut store) = store.single_mut() else {
        return;
    };
    if !store.path.as_os_str().is_empty() {
        return;
    }
    if let Ok(profile) = profiles.single() {
        store.path =
            PathBuf::from(StateDirectory(&profile.directories.0)).join(Storage::WINDOW_STATE);
    }
}

fn configure_crash_report_dir(
    profiles: Query<ActiveProfileQuery>,
    mut crashes: Query<&mut CrashConfig>,
) {
    let Ok(mut crash) = crashes.single_mut() else {
        return;
    };
    if !crash.report_dir.as_os_str().is_empty() {
        return;
    }
    if let Ok(profile) = profiles.single() {
        crash.report_dir =
            PathBuf::from(StateDirectory(&profile.directories.0)).join("crash-reports");
    }
}

fn sync_primary_display_work_area(
    primary: Query<&DisplayWorkArea, With<PrimaryDisplay>>,
    mut existing: Query<(Entity, &mut WindowDisplayWorkArea), With<DesktopDisplayWorkArea>>,
    mut commands: Commands,
) {
    let Ok(work_area) = primary.single() else {
        for (entity, _) in &existing {
            commands.entity(entity).despawn();
        }
        return;
    };
    let next = WindowDisplayWorkArea {
        x: work_area.x,
        y: work_area.y,
        width: work_area.width,
        height: work_area.height,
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

fn sync_global_hotkeys(
    keymap: Option<Single<Ref<Keymap>>>,
    mut last_synced: Single<&mut SyncedGlobalHotkeys>,
    mut sync_requests: MessageWriter<SyncHotkeysRequest>,
) {
    let Some(keymap) = keymap else {
        return;
    };
    if !keymap.is_added() && !keymap.is_changed() {
        return;
    }
    let mut seen = BTreeSet::new();
    let mut specs = Vec::new();
    for (_, binding) in &keymap.bindings {
        if !keymap.registered.contains(&binding.command) {
            continue;
        }
        let is_global = binding
            .when
            .as_ref()
            .is_some_and(|when| NormalizedWhen::from(when).0 == GLOBAL_HOTKEY_SCOPE);
        if !is_global || !seen.insert(binding.command.clone()) {
            continue;
        }
        let Shortcut::Direct(combo) = &binding.shortcut else {
            continue;
        };
        let debug = format!("{:?}", combo.key);
        let token = debug.strip_prefix("Key").unwrap_or(&debug);
        let Ok(key) = HotkeyKey::try_from(token) else {
            continue;
        };
        specs.push(HotkeyBindingSpec {
            id: HotkeyId::from(binding.command.as_str()),
            chord: HotkeyChord {
                modifiers: HotkeyModifiers {
                    shift: combo.modifiers.shift,
                    control: combo.modifiers.ctrl,
                    alt: combo.modifiers.alt,
                    super_key: combo.modifiers.super_key,
                },
                key,
            },
        });
    }
    specs.sort_by(|left, right| left.id.cmp(&right.id));
    if last_synced.0.is_none() && specs.is_empty() {
        last_synced.0 = Some(Vec::new());
        return;
    }
    if last_synced.0.as_ref() == Some(&specs) {
        return;
    }
    last_synced.0 = Some(specs.clone());
    sync_requests.write(SyncHotkeysRequest { bindings: specs });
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

fn open_git_repository_picker(
    mut requests: MessageReader<RepositoryDirectoryPickRequest>,
    pending: Query<&PendingGitRepositoryDialog>,
    mut open_requests: MessageWriter<OpenFileDialogRequest>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if pending
            .iter()
            .any(|picker| picker.webview == request.webview)
        {
            continue;
        }
        let entity = commands
            .spawn((
                OperationBundle::named("git.repository_picker"),
                OperationTarget::new(request.webview),
            ))
            .id();
        let dialog_id = DialogId(entity.to_bits());
        commands.entity(entity).insert(PendingGitRepositoryDialog {
            webview: request.webview,
            dialog_id,
        });
        open_requests.write(OpenFileDialogRequest {
            id: dialog_id,
            title: Some("Choose Git repository".to_string()),
            directory: Some(request.initial_directory.clone()),
            filters: Vec::new(),
            multiple: false,
            pick_directories: true,
        });
    }
}

fn finish_git_repository_picker(
    pending: Query<(Entity, &PendingGitRepositoryDialog, &OperationState)>,
    mut completed: MessageReader<FileDialogCompleted>,
    mut picked: MessageWriter<RepositoryDirectoryPicked>,
    mut commands: Commands,
) {
    for event in completed.read() {
        for (entity, picker, _) in &pending {
            if picker.dialog_id != event.id {
                continue;
            }
            if !event.cancelled
                && event.error.is_none()
                && let Some(path) = event.paths.first()
            {
                picked.write(RepositoryDirectoryPicked {
                    webview: picker.webview,
                    path: path.clone(),
                });
            }
            commands.entity(entity).despawn();
        }
    }
    for (entity, _, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).despawn();
        }
    }
}

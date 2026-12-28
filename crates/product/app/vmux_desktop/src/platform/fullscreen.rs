use bevy_app::prelude::*;
#[cfg(not(all(target_os = "macos", feature = "native-glass")))]
use bevy_ecs::prelude::*;
#[cfg(not(all(target_os = "macos", feature = "native-glass")))]
use bevy_window::{MonitorSelection, PrimaryWindow, Window, WindowMode};
#[cfg(not(all(target_os = "macos", feature = "native-glass")))]
use vmux_ecs::{WindowFullscreen, WindowFullscreenSet};
#[cfg(not(all(target_os = "macos", feature = "native-glass")))]
use vmux_layout::window::ToggleFullscreenRequest;

#[cfg(not(all(target_os = "macos", feature = "native-glass")))]
use crate::window::{ExitFullscreenRequest, PendingFullscreenRestore, WindowRestoreComplete};

pub(crate) struct WindowFullscreenPlatformPlugin;

impl Plugin for WindowFullscreenPlatformPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(all(target_os = "macos", feature = "native-glass"))]
        let _ = app;
        #[cfg(not(all(target_os = "macos", feature = "native-glass")))]
        app.add_message::<ToggleFullscreenRequest>()
            .add_message::<vmux_input::ExitFullscreenShortcut>()
            .add_systems(
                Update,
                (toggle, exit)
                    .chain()
                    .in_set(vmux_command::ReadCommandRequests),
            )
            .add_systems(Update, (sync, restore).in_set(WindowFullscreenSet));
    }
}

#[cfg(not(all(target_os = "macos", feature = "native-glass")))]
fn toggle(mut toggles: MessageReader<ToggleFullscreenRequest>, mut windows: Query<&mut Window>) {
    if toggles.read().count().is_multiple_of(2) {
        return;
    }
    let mut target = None;
    for window in &mut windows {
        if window.focused {
            target = Some(window);
            break;
        }
        if target.is_none() {
            target = Some(window);
        }
    }
    let Some(mut window) = target else {
        return;
    };
    let is_fullscreen = matches!(
        window.mode,
        WindowMode::BorderlessFullscreen(_) | WindowMode::Fullscreen(..)
    );
    window.mode = if is_fullscreen {
        WindowMode::Windowed
    } else {
        WindowMode::BorderlessFullscreen(MonitorSelection::Current)
    };
}

#[cfg(not(all(target_os = "macos", feature = "native-glass")))]
fn exit(
    mut exits: MessageReader<ExitFullscreenRequest>,
    mut shortcuts: MessageReader<vmux_input::ExitFullscreenShortcut>,
    mut windows: Query<&mut Window>,
) {
    let should_exit = exits.read().count() > 0 || shortcuts.read().count() > 0;
    if !should_exit {
        return;
    }
    let mut target = None;
    for window in &mut windows {
        if window.focused {
            target = Some(window);
            break;
        }
        if target.is_none() {
            target = Some(window);
        }
    }
    let Some(mut window) = target else {
        return;
    };
    window.mode = WindowMode::Windowed;
}

#[cfg(not(all(target_os = "macos", feature = "native-glass")))]
fn sync(mut windows: Query<(&Window, &mut WindowFullscreen)>) {
    for (window, mut fullscreen) in &mut windows {
        let is_fullscreen = matches!(
            window.mode,
            WindowMode::BorderlessFullscreen(_) | WindowMode::Fullscreen(..)
        );
        if fullscreen.0 != is_fullscreen {
            fullscreen.0 = is_fullscreen;
        }
    }
}

#[cfg(not(all(target_os = "macos", feature = "native-glass")))]
fn restore(
    mut window: Query<(Entity, &mut Window, &PendingFullscreenRestore), With<PrimaryWindow>>,
    mut commands: Commands,
) {
    let Ok((entity, mut window, pending)) = window.single_mut() else {
        return;
    };
    if pending.0 {
        window.mode = WindowMode::BorderlessFullscreen(MonitorSelection::Primary);
    }
    commands
        .entity(entity)
        .remove::<PendingFullscreenRestore>()
        .insert(WindowRestoreComplete);
}

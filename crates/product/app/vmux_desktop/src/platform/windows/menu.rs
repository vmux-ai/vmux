use bevy::ecs::system::NonSendMarker;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevy::winit::WINIT_WINDOWS;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use vmux_menu::{MenuBar, NativeMenuWindow};

pub(crate) struct WindowsMenuPlugin;

impl Plugin for WindowsMenuPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, attach_menu_bar);
    }
}

fn attach_menu_bar(
    _main_thread: NonSendMarker,
    primary: Query<Entity, With<PrimaryWindow>>,
    bars: Query<Entity, (With<MenuBar>, Without<NativeMenuWindow>)>,
    mut commands: Commands,
) {
    if bars.is_empty() {
        return;
    }
    let Ok(window_entity) = primary.single() else {
        return;
    };
    let hwnd = WINIT_WINDOWS.with_borrow(|windows| {
        let window = windows.get_window(window_entity)?;
        let handle = window.window_handle().ok()?;
        match handle.as_raw() {
            RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
            _ => None,
        }
    });
    let Some(hwnd) = hwnd else {
        return;
    };
    for bar in &bars {
        commands.entity(bar).try_insert(NativeMenuWindow(hwnd));
    }
}

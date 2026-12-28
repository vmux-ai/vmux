use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::NonSendMarker;
use bevy_window::PrimaryWindow;
use bevy_winit::WINIT_WINDOWS;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use vmux_window::menu::{MenuBar, NativeMenuWindow};

pub(crate) struct WindowsMenuPlugin;

impl Plugin for WindowsMenuPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, attach_menu_bar);
    }
}

fn attach_menu_bar(
    _main_thread: NonSendMarker,
    primary: Query<Entity, With<PrimaryWindow>>,
    bars: Populated<Entity, (With<MenuBar>, Without<NativeMenuWindow>)>,
    mut commands: Commands,
) {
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

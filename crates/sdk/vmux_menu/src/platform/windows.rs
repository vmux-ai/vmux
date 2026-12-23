use bevy_app::{App, Plugin, PostUpdate, Startup};
use bevy_ecs::prelude::*;
use muda::ContextMenu as MudaContextMenu;

use crate::NativeMenuWindow;
use crate::native::{NativeMenu, NativeMenuSet};

pub(crate) struct WindowsMenuPlatformPlugin;

impl Plugin for WindowsMenuPlatformPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, probe_availability.in_set(NativeMenuSet::Probe))
            .add_systems(
                PostUpdate,
                (
                    probe_availability.in_set(NativeMenuSet::Probe),
                    present.in_set(NativeMenuSet::Present),
                ),
            );
    }
}

fn probe_availability(mut native: NonSendMut<NativeMenu>) {
    native.available = true;
}

fn present(mut native: NonSendMut<NativeMenu>) {
    if let Some(Some(NativeMenuWindow(hwnd))) = native.pending_bar_init.take()
        && hwnd != 0
        && let Some(menu) = native.menu_bar.as_ref()
    {
        let _ = unsafe { menu.init_for_hwnd(hwnd) };
    }
    if let Some(view) = native.pending_context_show.take()
        && view != 0
        && let Some(menu) = native.context_menu.as_ref()
    {
        unsafe {
            menu.show_context_menu_for_hwnd(view as isize, None);
        }
    }
}

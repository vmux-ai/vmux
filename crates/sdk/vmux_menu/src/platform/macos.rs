use std::ffi::c_void;

use bevy_app::{App, Plugin, PostUpdate, Startup};
use bevy_ecs::prelude::*;
use muda::ContextMenu as MudaContextMenu;
use objc2_foundation::MainThreadMarker;

use crate::native::{NativeMenu, NativeMenuSet};

pub(crate) struct MacosMenuPlatformPlugin;

impl Plugin for MacosMenuPlatformPlugin {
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
    native.available = MainThreadMarker::new().is_some();
}

fn present(mut native: NonSendMut<NativeMenu>) {
    if native.pending_bar_init.take().is_some()
        && let Some(menu) = native.menu_bar.as_ref()
    {
        menu.init_for_nsapp();
    }
    if let Some(view) = native.pending_context_show.take()
        && view != 0
        && let Some(menu) = native.context_menu.as_ref()
    {
        unsafe {
            menu.show_context_menu_for_nsview(view as *mut c_void, None);
        }
    }
}

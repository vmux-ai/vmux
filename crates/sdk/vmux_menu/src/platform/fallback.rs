use bevy_app::{App, Plugin, PostUpdate, Startup};
use bevy_ecs::prelude::*;

use crate::native::{NativeMenu, NativeMenuSet};

pub(crate) struct FallbackMenuPlatformPlugin;

impl Plugin for FallbackMenuPlatformPlugin {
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
    native.pending_bar_init = None;
    native.pending_context_show = None;
}

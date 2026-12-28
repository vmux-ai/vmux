use bevy_app::{App, Plugin, PostUpdate, Startup};
use bevy_ecs::prelude::*;

use crate::menu::accelerator::AcceleratorSpec;
use crate::menu::native::{NativeMenu, NativeMenuSet};
use crate::menu::{Entry, NativeMenuWindow, Separator, Submenu};

pub(crate) struct OtherMenuPlatformPlugin;

impl Plugin for OtherMenuPlatformPlugin {
    fn build(&self, app: &mut App) {
        if app
            .world_mut()
            .query::<&TrackedMenuHost>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("Fallback menu host"), TrackedMenuHost::default()));
        }
        app.add_systems(Startup, probe_availability.in_set(NativeMenuSet::Probe))
            .add_systems(
                PostUpdate,
                (
                    probe_availability.in_set(NativeMenuSet::Probe),
                    (present_bar, present_context)
                        .chain()
                        .in_set(NativeMenuSet::Present),
                ),
            );
    }
}

#[derive(Component, Default)]
struct TrackedMenuHost {
    window: Option<NativeMenuWindow>,
    bar_items: usize,
    context_view: Option<usize>,
    context_items: usize,
}

fn probe_availability(mut native: Single<&mut NativeMenu>) {
    native.available = true;
}

fn present_bar(
    mut native: Single<&mut NativeMenu>,
    mut host: Single<&mut TrackedMenuHost>,
    children_q: Query<&Children>,
    submenus: Query<&Submenu>,
    entries: Query<&Entry>,
    separators: Query<(), With<Separator>>,
) {
    if native.pending_clear_bar {
        native.pending_clear_bar = false;
        host.window = None;
        host.bar_items = 0;
    }
    let Some(bar_entity) = native.pending_bar.take() else {
        return;
    };
    let next_window = native.pending_bar_window.take();
    if host.window != next_window {
        host.window = next_window;
    }
    let mut count = 0usize;
    let mut stack = vec![bar_entity];
    while let Some(entity) = stack.pop() {
        let Ok(children) = children_q.get(entity) else {
            continue;
        };
        for child in children.iter() {
            if submenus.contains(child) {
                count = count.saturating_add(1);
                stack.push(child);
            } else if let Ok(entry) = entries.get(child) {
                if let Some(raw) = entry.accelerator.as_deref()
                    && let Ok(spec) = AcceleratorSpec::try_from(raw)
                {
                    let _ = String::from(spec);
                }
                count = count.saturating_add(1);
            } else if separators.contains(child) {
                count = count.saturating_add(1);
            }
        }
    }
    if host.bar_items != count {
        host.bar_items = count;
    }
}

fn present_context(
    mut native: Single<&mut NativeMenu>,
    mut host: Single<&mut TrackedMenuHost>,
    children_q: Query<&Children>,
    submenus: Query<&Submenu>,
) {
    let Some((root, view_addr)) = native.pending_context.take() else {
        return;
    };
    if host.context_view != Some(view_addr) {
        host.context_view = Some(view_addr);
    }
    let mut count = 0usize;
    let mut stack = vec![root];
    while let Some(entity) = stack.pop() {
        let Ok(children) = children_q.get(entity) else {
            continue;
        };
        for child in children.iter() {
            count = count.saturating_add(1);
            if submenus.contains(child) {
                stack.push(child);
            }
        }
    }
    if host.context_items != count {
        host.context_items = count;
    }
}

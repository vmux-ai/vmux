use bevy::ecs::system::Commands;
use bevy::prelude::*;
use bevy::window::Window;
use std::time::Instant;
use vmux_api::input::KeyModifiers;
use vmux_flex::prelude::*;
use vmux_history::LastActivatedAt;

use super::{FocusRequest, Pane, PaneDrag, PaneSplit};
use crate::{
    host::command::LayoutRequestSet,
    stack::{ActiveTabParam, LayoutFocus},
};

const HOVER_COOLDOWN_MS: u64 = 300;

pub(super) struct FocusPlugin;

impl Plugin for FocusPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<vmux_ecs::PrimitivesPlugin>() {
            app.add_plugins(vmux_ecs::PrimitivesPlugin);
        }
        app.add_message::<FocusRequest>()
            .add_message::<crate::SelectRequest>()
            .configure_sets(
                Update,
                crate::PaneSet::Select.in_set(LayoutRequestSet::Handle),
            )
            .add_systems(
                Update,
                select
                    .in_set(LayoutRequestSet::Handle)
                    .before(crate::PaneSet::Select),
            )
            .add_systems(PostUpdate, (track_last, warp_cursor_to_active));
        app.add_systems(
            Update,
            (initialize_pointer, ApplyDeferred, from_pointer)
                .chain()
                .after(crate::window::WindowFocusSet)
                .after(super::resize::PointerResizeSet)
                .before(crate::PaneSet::Select)
                .before(crate::active::ActiveSystemSet::Descendants)
                .before(crate::stack::ComputeFocusSet)
                .before(vmux_input::PointerSet::Route),
        );
    }
}

#[derive(Component)]
pub struct PaneHoverCooldown(Instant);

impl PaneHoverCooldown {
    pub fn start() -> Self {
        Self(Instant::now())
    }
}

struct PaneHoverCooldownOps<'a>(&'a PaneHoverCooldown);

impl PaneHoverCooldownOps<'_> {
    fn active(&self) -> bool {
        self.0.0.elapsed().as_millis() < HOVER_COOLDOWN_MS as u128
    }
}

#[derive(Component)]
pub struct PendingCursorWarp;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LastFocusedPane {
    pub current: Option<Entity>,
    pub previous: Option<Entity>,
}

fn track_last(
    mut tabs: Query<
        (Entity, Option<&mut LastFocusedPane>),
        (
            With<crate::tab::Tab>,
            Without<crate::presentation::Retiring>,
        ),
    >,
    focus_query: LayoutFocus,
    mut commands: Commands,
) {
    for (tab, history) in &mut tabs {
        let Some(pane) = focus_query.pane(tab) else {
            continue;
        };
        match history {
            Some(mut history) => {
                if history.current != Some(pane) {
                    history.previous = history.current;
                    history.current = Some(pane);
                }
            }
            None => {
                commands.entity(tab).insert(LastFocusedPane {
                    current: Some(pane),
                    previous: None,
                });
            }
        }
    }
}

#[derive(bevy::ecs::system::SystemParam)]
struct DirectionalFocus<'w, 's> {
    pane_hierarchy: crate::pane::PaneHierarchy<'w, 's>,
    pane_activity: Query<'w, 's, (Entity, &'static LastActivatedAt), With<Pane>>,
    pane_layout: Query<'w, 's, &'static ComputedNode, With<Pane>>,
}

impl DirectionalFocus<'_, '_> {
    fn target(
        &self,
        current: Entity,
        panes: &[Entity],
        pane_dir: vmux_api::open_target::PaneDirection,
    ) -> Option<Entity> {
        let direction = match pane_dir {
            vmux_api::open_target::PaneDirection::Left => Vec2::new(-1.0, 0.0),
            vmux_api::open_target::PaneDirection::Right => Vec2::new(1.0, 0.0),
            vmux_api::open_target::PaneDirection::Top => Vec2::new(0.0, -1.0),
            vmux_api::open_target::PaneDirection::Bottom => Vec2::new(0.0, 1.0),
        };
        let mut candidates = Vec::new();
        if let Ok(&current_layout) = self.pane_layout.get(current) {
            for pane in panes {
                if *pane == current {
                    continue;
                }
                let Ok(&candidate_layout) = self.pane_layout.get(*pane) else {
                    continue;
                };
                let delta = (candidate_layout.center - current_layout.center).dot(direction);
                if delta <= 0.0 {
                    continue;
                }
                let overlaps = if direction.x.abs() > 0.5 {
                    vmux_flex::ComputedNodeOps(&current_layout).overlaps_rows(candidate_layout)
                } else {
                    vmux_flex::ComputedNodeOps(&current_layout).overlaps_columns(candidate_layout)
                };
                if overlaps {
                    let gap = (delta
                        - 0.5 * (candidate_layout.size + current_layout.size).dot(direction.abs()))
                    .max(0.0);
                    candidates.push((*pane, gap));
                }
            }
        }
        let min_gap = candidates
            .iter()
            .map(|(_, gap)| *gap)
            .fold(f32::INFINITY, f32::min);
        vmux_ecs::LastActivatedAtOps::latest(
            candidates
                .iter()
                .filter(|(_, gap)| *gap <= min_gap + 1.0)
                .filter_map(|&(entity, _)| self.pane_activity.get(entity).ok())
                .map(|(entity, activated_at)| (entity, *activated_at)),
        )
        .or_else(|| self.pane_hierarchy.sibling(current, pane_dir))
    }
}

#[allow(clippy::too_many_arguments)]
fn select(
    mut reader: MessageReader<FocusRequest>,
    active_tab_param: ActiveTabParam,
    focus_query: LayoutFocus,
    last_focused: Query<&LastFocusedPane>,
    directional: DirectionalFocus,
    mut commands: Commands,
    mut selections: MessageWriter<crate::SelectRequest>,
) {
    for request in reader.read() {
        let Some(tab) = active_tab_param.get() else {
            continue;
        };
        let panes = focus_query.leaves(tab);
        if panes.len() < 2 {
            continue;
        }
        let Some(current) = focus_query.pane(tab) else {
            continue;
        };
        let target = if request.last {
            let Some(previous) = last_focused
                .get(tab)
                .ok()
                .and_then(|history| history.previous)
                .filter(|prev| *prev != current && panes.contains(prev))
            else {
                continue;
            };
            previous
        } else if let Some(pane_dir) = request.direction {
            let Some(target) = directional.target(current, &panes, pane_dir) else {
                continue;
            };
            target
        } else {
            let Some(index) = panes.iter().position(|pane| *pane == current) else {
                continue;
            };
            panes[(index + 1) % panes.len()]
        };
        selections.write(crate::SelectRequest {
            root: tab,
            pane: target,
        });
        commands
            .entity(target)
            .insert((PaneHoverCooldown::start(), PendingCursorWarp));
    }
}

#[derive(Component, Default)]
pub(super) struct PointerFocus {
    sequence: u64,
    position: Option<Vec2>,
    buttons: u8,
    modifiers: Option<KeyModifiers>,
}

struct PointerFocusMut<'a>(&'a mut PointerFocus);

impl PointerFocusMut<'_> {
    fn sample(&mut self, pointer: &vmux_input::PointerState) -> Option<(Vec2, bool, bool)> {
        if pointer.sequence == self.0.sequence {
            return None;
        }
        let clicked = pointer.press_sequence > self.0.sequence;
        let moved = pointer.motion_sequence == pointer.sequence;
        self.0.sequence = pointer.sequence;
        let position = if clicked {
            pointer.press_position_px
        } else {
            pointer.position_px
        }?;
        let buttons = u8::from(pointer.buttons.left)
            | (u8::from(pointer.buttons.right) << 1)
            | (u8::from(pointer.buttons.middle) << 2);
        self.0.position = Some(position);
        self.0.buttons = buttons;
        self.0.modifiers = if clicked {
            pointer.press_modifiers
        } else {
            pointer.modifiers
        };
        Some((position, clicked, moved && buttons == 0))
    }
}

struct PointerFocusOps<'a>(&'a PointerFocus);

impl PointerFocusOps<'_> {
    fn held(&self, keys: &ButtonInput<KeyCode>) -> bool {
        if let Some(modifiers) = self.0.modifiers {
            return modifiers.shift;
        }
        keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight)
    }

    fn active(&self, keys: &ButtonInput<KeyCode>) -> bool {
        if let Some(modifiers) = self.0.modifiers {
            return modifiers.ctrl || modifiers.shift;
        }
        keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::ControlRight) || self.held(keys)
    }
}

fn initialize_pointer(
    windows: Query<Entity, (With<Window>, Without<PointerFocus>)>,
    mut commands: Commands,
) {
    for window in &windows {
        commands.entity(window).insert(PointerFocus::default());
    }
}

fn from_pointer(
    mut windows: Query<(&Window, &vmux_input::PointerState, &mut PointerFocus)>,
    focused_window: crate::window::FocusedWindow,
    overlays: super::OverlayInput,
    hierarchy: crate::window::WindowHierarchy,
    leaf_panes: Query<&ComputedNode, (With<Pane>, Without<PaneSplit>)>,
    pane_cooldowns: Query<&PaneHoverCooldown>,
    active_tab: ActiveTabParam,
    focus: LayoutFocus,
    keys: Res<ButtonInput<KeyCode>>,
    active_drags: Query<(), With<PaneDrag>>,
    mut selections: MessageWriter<crate::SelectRequest>,
    mut commands: Commands,
) {
    let Some(window_entity) = focused_window.entity() else {
        return;
    };
    let Ok((window, input, mut pointer)) = windows.get_mut(window_entity) else {
        return;
    };
    let Some((position, clicked, moved)) = PointerFocusMut(&mut pointer).sample(input) else {
        return;
    };
    if input.cancelled
        || !window.focused
        || overlays.owns(window_entity)
        || !active_drags.is_empty()
        || PointerFocusOps(&pointer).held(&keys)
    {
        return;
    }
    if !clicked && (!moved || PointerFocusOps(&pointer).active(&keys)) {
        return;
    }
    let Some(tab) = active_tab.get() else {
        return;
    };
    let mut target = None;
    for pane in focus.leaves(tab) {
        if hierarchy.get(pane) != Some(window_entity) {
            continue;
        }
        if let Ok(layout) = leaf_panes.get(pane)
            && !vmux_flex::ComputedNodeOps(layout).is_empty()
            && vmux_flex::ComputedNodeOps(layout).contains(position)
        {
            target = Some(pane);
            break;
        }
    }
    let Some(target) = target else {
        return;
    };
    let current = focus.pane(tab);
    if let Some(current) = current
        && let Ok(cooldown) = pane_cooldowns.get(current)
    {
        if !clicked && PaneHoverCooldownOps(cooldown).active() {
            return;
        }
        commands.entity(current).remove::<PaneHoverCooldown>();
    }
    if current == Some(target) {
        return;
    }
    selections.write(crate::SelectRequest {
        root: tab,
        pane: target,
    });
}

fn warp_cursor_to_active(
    pane_layout: Query<
        (Entity, &ComputedNode),
        (With<Pane>, Without<PaneSplit>, With<PendingCursorWarp>),
    >,
    hierarchy: crate::window::WindowHierarchy,
    mut windows: Query<&mut Window>,
    mut commands: Commands,
) {
    for (target, layout) in &pane_layout {
        if vmux_flex::ComputedNodeOps(layout).is_empty() {
            continue;
        }
        let Some(window_entity) = hierarchy.get(target) else {
            commands.entity(target).remove::<PendingCursorWarp>();
            continue;
        };
        if let Ok(mut window) = windows.get_mut(window_entity) {
            window.set_physical_cursor_position(Some(layout.center.as_dvec2()));
        }
        commands.entity(target).remove::<PendingCursorWarp>();
    }
}

#[cfg(test)]
mod tests;

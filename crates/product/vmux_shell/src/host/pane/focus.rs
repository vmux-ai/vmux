use std::time::Instant;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use bevy_input::prelude::*;
use bevy_math::prelude::*;
use bevy_window::Window;
use vmux_api::input::KeyModifiers;
use vmux_api::open_target::PaneDirection;
use vmux_cef::prelude::HostWindow;
use vmux_contract::{OverlayShownInline, OverlayState, WindowOverlay};
use vmux_ecs::input::PointerState;
use vmux_ecs::{KeyboardOwner, LastActivatedAt, PointerSet};
use vmux_flex::prelude::*;

use super::resize::PointerResizeSet;
use super::{FocusRequest, LeafPane, Pane, PaneDrag, PaneHierarchy};
use crate::active::ActiveSystemSet;
use crate::host::command::LayoutRequestSet;
use crate::presentation::Retiring;
use crate::stack::{ActiveTabParam, ComputeFocusSet, LayoutFocus};
use crate::tab::Tab;
use crate::window::{FocusedWindow, WindowFocusSet, WindowHierarchy};
use crate::{PaneSet, SelectRequest};

const HOVER_COOLDOWN_MS: u64 = 300;

pub(super) struct FocusPlugin;

impl Plugin for FocusPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<FocusRequest>()
            .add_message::<SelectRequest>()
            .configure_sets(Update, PaneSet::Select.in_set(LayoutRequestSet::Handle))
            .add_systems(
                Update,
                select
                    .in_set(LayoutRequestSet::Handle)
                    .before(PaneSet::Select),
            )
            .add_systems(PostUpdate, (track_last, warp_cursor_to_active));
        app.add_systems(
            Update,
            (
                initialize_pointer,
                ApplyDeferred,
                sample_pointer,
                from_pointer,
            )
                .chain()
                .after(WindowFocusSet)
                .after(PointerResizeSet)
                .before(PaneSet::Select)
                .before(ActiveSystemSet::Descendants)
                .before(ComputeFocusSet)
                .before(PointerSet::Route),
        );
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct PaneHoverCooldown(Instant);

impl Default for PaneHoverCooldown {
    fn default() -> Self {
        Self(Instant::now())
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct PendingCursorWarp;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LastFocusedPane {
    pub current: Option<Entity>,
    pub previous: Option<Entity>,
}

fn track_last(
    mut tabs: Populated<(Entity, Option<&mut LastFocusedPane>), (With<Tab>, Without<Retiring>)>,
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

fn select(
    mut reader: PopulatedMessageReader<FocusRequest>,
    active_tab_param: ActiveTabParam,
    focus_query: LayoutFocus,
    last_focused: Query<&LastFocusedPane>,
    pane_hierarchy: PaneHierarchy,
    pane_nodes: Query<(Entity, Option<&ComputedNode>, Option<&LastActivatedAt>), With<Pane>>,
    mut commands: Commands,
    mut selections: MessageWriter<SelectRequest>,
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
            let direction = match pane_dir {
                PaneDirection::Left => Vec2::new(-1.0, 0.0),
                PaneDirection::Right => Vec2::new(1.0, 0.0),
                PaneDirection::Top => Vec2::new(0.0, -1.0),
                PaneDirection::Bottom => Vec2::new(0.0, 1.0),
            };
            let mut candidates = Vec::new();
            if let Ok((_, Some(&current_layout), _)) = pane_nodes.get(current) {
                for &pane in &panes {
                    if pane == current {
                        continue;
                    }
                    let Ok((_, Some(&candidate_layout), _)) = pane_nodes.get(pane) else {
                        continue;
                    };
                    let delta = (candidate_layout.center - current_layout.center).dot(direction);
                    if delta <= 0.0 {
                        continue;
                    }
                    let current_rect = NodeRect::from(current_layout);
                    let candidate_rect = NodeRect::from(candidate_layout);
                    let overlaps = if direction.x.abs() > 0.5 {
                        current_rect.min.y.max(candidate_rect.min.y)
                            < current_rect.max.y.min(candidate_rect.max.y)
                    } else {
                        current_rect.min.x.max(candidate_rect.min.x)
                            < current_rect.max.x.min(candidate_rect.max.x)
                    };
                    if overlaps {
                        let gap = (delta
                            - 0.5
                                * (candidate_layout.size + current_layout.size)
                                    .dot(direction.abs()))
                        .max(0.0);
                        candidates.push((pane, gap));
                    }
                }
            }
            let min_gap = candidates
                .iter()
                .map(|(_, gap)| *gap)
                .fold(f32::INFINITY, f32::min);
            let Some(target) = (candidates
                .iter()
                .filter(|(_, gap)| *gap <= min_gap + 1.0)
                .filter_map(|&(entity, _)| {
                    pane_nodes
                        .get(entity)
                        .ok()
                        .and_then(|(e, _, at)| at.map(|at| (e, *at)))
                }))
            .max_by_key(|(_, activated_at)| activated_at.0)
            .map(|(entity, _)| entity)
            .or_else(|| pane_hierarchy.sibling(current, pane_dir)) else {
                continue;
            };
            target
        } else {
            let Some(index) = panes.iter().position(|pane| *pane == current) else {
                continue;
            };
            panes[(index + 1) % panes.len()]
        };
        selections.write(SelectRequest {
            root: tab,
            pane: target,
        });
        commands
            .entity(target)
            .insert((PaneHoverCooldown::default(), PendingCursorWarp));
    }
}

#[derive(Component, Default)]
pub(super) struct PointerFocus {
    sequence: u64,
    position: Option<Vec2>,
    buttons: u8,
    modifiers: Option<KeyModifiers>,
    pending: Option<(Vec2, bool)>,
}

fn initialize_pointer(
    windows: Populated<Entity, (With<Window>, Without<PointerFocus>)>,
    mut commands: Commands,
) {
    for window in &windows {
        commands.entity(window).insert(PointerFocus::default());
    }
}

fn sample_pointer(
    mut windows: Query<(&Window, &PointerState, &mut PointerFocus)>,
    overlay_owners: Query<
        (
            Option<&HostWindow>,
            Option<&Node>,
            Option<&Visibility>,
            Has<KeyboardOwner>,
            Has<OverlayShownInline>,
        ),
        With<WindowOverlay>,
    >,
    focused_window: FocusedWindow,
    keys: Res<ButtonInput<KeyCode>>,
    active_drags: Query<(), With<PaneDrag>>,
) {
    for (_, _, mut pointer) in &mut windows {
        pointer.pending = None;
    }
    let Some(window_entity) = focused_window.entity() else {
        return;
    };
    let Ok((window, input, mut pointer)) = windows.get_mut(window_entity) else {
        return;
    };
    if input.sequence == pointer.sequence {
        return;
    }
    let clicked = input.press_sequence > pointer.sequence;
    let moved = input.motion_sequence == input.sequence;
    pointer.sequence = input.sequence;
    let Some(position) = (if clicked {
        input.press_position_px
    } else {
        input.position_px
    }) else {
        return;
    };
    let buttons = u8::from(input.buttons.left)
        | (u8::from(input.buttons.right) << 1)
        | (u8::from(input.buttons.middle) << 2);
    pointer.position = Some(position);
    pointer.buttons = buttons;
    pointer.modifiers = if clicked {
        input.press_modifiers
    } else {
        input.modifiers
    };
    let moved = moved && buttons == 0;
    let shift_held = match pointer.modifiers {
        Some(modifiers) => modifiers.shift,
        None => keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight),
    };
    let modifier_active = match pointer.modifiers {
        Some(modifiers) => modifiers.ctrl || modifiers.shift,
        None => {
            keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::ControlRight) || shift_held
        }
    };
    let overlay_owns = overlay_owners
        .iter()
        .any(|(owner, node, visibility, keyboard, inline)| {
            !owner.is_some_and(|owner| owner.0 != window_entity)
                && OverlayState::from((
                    node.map_or(Display::Flex, |node| node.display),
                    visibility.copied().unwrap_or_default(),
                    keyboard,
                    inline,
                )) != OverlayState::Closed
        });
    if input.cancelled
        || !window.focused
        || overlay_owns
        || !active_drags.is_empty()
        || shift_held
        || (!clicked && (!moved || modifier_active))
    {
        return;
    }
    pointer.pending = Some((position, clicked));
}

fn from_pointer(
    mut pointers: Query<(Entity, &mut PointerFocus)>,
    hierarchy: WindowHierarchy,
    panes: Query<(
        Option<&ComputedNode>,
        Option<&PaneHoverCooldown>,
        Has<Pane>,
        Has<super::PaneSplit>,
    )>,
    active_tab: ActiveTabParam,
    focus: LayoutFocus,
    mut selections: MessageWriter<SelectRequest>,
    mut commands: Commands,
) {
    let sample = pointers
        .iter_mut()
        .find_map(|(window, mut pointer)| pointer.pending.take().map(|(p, c)| (window, p, c)));
    let Some((window_entity, position, clicked)) = sample else {
        return;
    };
    let Some(tab) = active_tab.get() else {
        return;
    };
    let mut target = None;
    for pane in focus.leaves(tab) {
        if hierarchy.get(pane) != Some(window_entity) {
            continue;
        }
        if let Ok((Some(layout), _, true, false)) = panes.get(pane) {
            let rect = NodeRect::from(layout);
            if !rect.is_empty && bool::from(NodeRectPoint(rect, position)) {
                target = Some(pane);
                break;
            }
        }
    }
    let Some(target) = target else {
        return;
    };
    let current = focus.pane(tab);
    if let Some(current) = current
        && let Ok((_, Some(cooldown), _, _)) = panes.get(current)
    {
        if !clicked && cooldown.0.elapsed().as_millis() < HOVER_COOLDOWN_MS as u128 {
            return;
        }
        commands.entity(current).remove::<PaneHoverCooldown>();
    }
    if current == Some(target) {
        return;
    }
    selections.write(SelectRequest {
        root: tab,
        pane: target,
    });
}

fn warp_cursor_to_active(
    pane_layout: Populated<(Entity, &ComputedNode), (LeafPane, With<PendingCursorWarp>)>,
    hierarchy: WindowHierarchy,
    mut windows: Query<&mut Window>,
    mut commands: Commands,
) {
    for (target, layout) in &pane_layout {
        if NodeRect::from(layout).is_empty {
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

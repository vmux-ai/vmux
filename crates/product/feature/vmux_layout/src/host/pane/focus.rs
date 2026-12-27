use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::{Commands, SystemParam};
use bevy_input::prelude::*;
use bevy_math::prelude::*;
use bevy_window::Window;
use std::time::Instant;
use vmux_api::input::KeyModifiers;
use vmux_cef::prelude::HostWindow;
use vmux_ecs::LastActivatedAt;
use vmux_flex::prelude::*;

use super::{FocusRequest, LeafPane, Pane, PaneDrag};
use crate::{
    host::command::LayoutRequestSet,
    stack::{ActiveTabParam, LayoutFocus},
};

const HOVER_COOLDOWN_MS: u64 = 300;

pub(super) struct FocusPlugin;

impl Plugin for FocusPlugin {
    fn build(&self, app: &mut App) {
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
                .before(vmux_ecs::PointerSet::Route),
        );
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct PaneHoverCooldown(Instant);

impl PaneHoverCooldown {
    pub fn start() -> Self {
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
    mut tabs: Populated<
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

#[derive(SystemParam)]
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
                    vmux_flex::NodeRect::from(current_layout)
                        .overlaps_rows(vmux_flex::NodeRect::from(candidate_layout))
                } else {
                    vmux_flex::NodeRect::from(current_layout)
                        .overlaps_columns(vmux_flex::NodeRect::from(candidate_layout))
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

fn select(
    mut reader: PopulatedMessageReader<FocusRequest>,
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

#[derive(SystemParam)]
struct PointerFocusInput<'w, 's> {
    windows: Query<
        'w,
        's,
        (
            &'static Window,
            &'static vmux_ecs::input::PointerState,
            &'static mut PointerFocus,
        ),
    >,
    overlay_owners: Query<
        'w,
        's,
        (
            Option<&'static HostWindow>,
            Option<&'static Node>,
            Option<&'static Visibility>,
            Has<vmux_ecs::KeyboardOwner>,
            Has<vmux_contract::OverlayShownInline>,
        ),
        With<vmux_contract::WindowOverlay>,
    >,
    focused_window: crate::window::FocusedWindow<'w, 's>,
    keys: Res<'w, ButtonInput<KeyCode>>,
    active_drags: Query<'w, 's, (), With<PaneDrag>>,
}

impl PointerFocusInput<'_, '_> {
    fn sample(&mut self) -> Option<(Entity, Vec2, bool)> {
        let window_entity = self.focused_window.entity()?;
        let (window, input, mut pointer) = self.windows.get_mut(window_entity).ok()?;
        if input.sequence == pointer.sequence {
            return None;
        }
        let clicked = input.press_sequence > pointer.sequence;
        let moved = input.motion_sequence == input.sequence;
        pointer.sequence = input.sequence;
        let position = if clicked {
            input.press_position_px
        } else {
            input.position_px
        }?;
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
            None => self.keys.pressed(KeyCode::ShiftLeft) || self.keys.pressed(KeyCode::ShiftRight),
        };
        let modifier_active = match pointer.modifiers {
            Some(modifiers) => modifiers.ctrl || modifiers.shift,
            None => {
                self.keys.pressed(KeyCode::ControlLeft)
                    || self.keys.pressed(KeyCode::ControlRight)
                    || shift_held
            }
        };
        let overlay_owns =
            self.overlay_owners
                .iter()
                .any(|(owner, node, visibility, keyboard, inline)| {
                    !owner.is_some_and(|owner| owner.0 != window_entity)
                        && vmux_contract::OverlayState::resolve(
                            node.map_or(Display::Flex, |node| node.display),
                            visibility.copied().unwrap_or_default(),
                            keyboard,
                            inline,
                        )
                        .owns_input()
                });
        if input.cancelled
            || !window.focused
            || overlay_owns
            || !self.active_drags.is_empty()
            || shift_held
        {
            return None;
        }
        if !clicked && (!moved || modifier_active) {
            return None;
        }
        Some((window_entity, position, clicked))
    }
}

fn initialize_pointer(
    windows: Populated<Entity, (With<Window>, Without<PointerFocus>)>,
    mut commands: Commands,
) {
    for window in &windows {
        commands.entity(window).insert(PointerFocus::default());
    }
}

fn from_pointer(
    mut input: PointerFocusInput,
    hierarchy: crate::window::WindowHierarchy,
    leaf_panes: Query<&ComputedNode, LeafPane>,
    pane_cooldowns: Query<&PaneHoverCooldown>,
    active_tab: ActiveTabParam,
    focus: LayoutFocus,
    mut selections: MessageWriter<crate::SelectRequest>,
    mut commands: Commands,
) {
    let Some((window_entity, position, clicked)) = input.sample() else {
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
        if let Ok(layout) = leaf_panes.get(pane) {
            let rect = NodeRect::from(layout);
            if !rect.is_empty() && rect.contains(position) {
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
        && let Ok(cooldown) = pane_cooldowns.get(current)
    {
        if !clicked && cooldown.0.elapsed().as_millis() < HOVER_COOLDOWN_MS as u128 {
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
    pane_layout: Populated<(Entity, &ComputedNode), (LeafPane, With<PendingCursorWarp>)>,
    hierarchy: crate::window::WindowHierarchy,
    mut windows: Query<&mut Window>,
    mut commands: Commands,
) {
    for (target, layout) in &pane_layout {
        if NodeRect::from(layout).is_empty() {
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

use bevy::{
    ecs::system::{Commands, SystemParam},
    prelude::*,
    window::{CursorIcon, SystemCursorIcon, Window},
};
use vmux_flex::prelude::*;

use super::super::{OverlayInput, Pane, PaneSplit, PaneSplitDirection};
use super::{
    PaneDrag, PanePairResize, PanePairSizes, PaneSize, PointerResizeSet, ResizeGrip,
    ResizeGripMasks, ResizeGripOps,
};
use crate::stack::ActiveTabParam;

pub(super) struct PointerResizePlugin;

impl Plugin for PointerResizePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (initialize, ApplyDeferred, dispatch)
                .chain()
                .in_set(PointerResizeSet)
                .after(crate::window::WindowFocusSet)
                .after(crate::host::space::CurrentSpaceSet)
                .before(vmux_input::PointerSet::Route),
        )
        .add_observer(drag);
    }
}

#[derive(Component, Default)]
struct PointerCursor(u64);

#[derive(SystemParam)]
struct PointerCursors<'w, 's> {
    windows:
        Query<'w, 's, (Option<&'static ResizeGrip>, Option<&'static CursorIcon>), With<Window>>,
    commands: Commands<'w, 's>,
}

impl PointerCursors<'_, '_> {
    fn publish(&mut self, window: Entity, mut grip: ResizeGrip, icon: CursorIcon) {
        let Ok((current, cursor)) = self.windows.get(window) else {
            return;
        };
        grip.previous_cursor = match current {
            Some(current) => current.previous_cursor.clone(),
            None => cursor.cloned(),
        };
        if current != Some(&grip) {
            self.commands.entity(window).insert(grip);
        }
        if cursor != Some(&icon) {
            self.commands.entity(window).insert(icon);
        }
    }

    fn release(&mut self, window: Entity) {
        let Ok((Some(grip), _)) = self.windows.get(window) else {
            return;
        };
        self.commands.entity(window).remove::<ResizeGrip>();
        if let Some(cursor) = &grip.previous_cursor {
            self.commands.entity(window).insert(cursor.clone());
        } else {
            self.commands.entity(window).remove::<CursorIcon>();
        }
    }
}

fn initialize(
    windows: Query<Entity, (With<Window>, Without<PointerCursor>)>,
    mut commands: Commands,
) {
    for window in &windows {
        commands
            .entity(window)
            .insert((PointerCursor::default(), ResizeGripMasks::default()));
    }
}

#[derive(SystemParam)]
struct ResizeScene<'w, 's> {
    windows: Query<'w, 's, (Entity, &'static Window, &'static vmux_input::PointerState)>,
    focused: crate::window::FocusedWindow<'w, 's>,
    overlays: OverlayInput<'w, 's>,
    windows_for: crate::window::WindowHierarchy<'w, 's>,
    active: ActiveTabParam<'w, 's>,
    panes: crate::Hierarchy<'w, 's>,
    splits: Query<'w, 's, (Entity, &'static PaneSplit, &'static Children), With<Pane>>,
    layouts: Query<'w, 's, &'static ComputedNode>,
}

#[derive(SystemParam)]
struct ResizeControl<'w, 's> {
    feedback: PointerCursors<'w, 's>,
    drags: Query<'w, 's, (Entity, &'static PaneDrag)>,
    captures: Query<'w, 's, &'static mut vmux_input::PointerCapture, With<Window>>,
    cursors: Query<'w, 's, &'static mut PointerCursor, With<Window>>,
    commands: Commands<'w, 's>,
}

#[derive(SystemParam)]
struct ResizeSizes<'w, 's> {
    nodes: Query<'w, 's, &'static mut Node, Without<vmux_ecs::WindowOverlay>>,
    panes: Query<'w, 's, &'static mut PaneSize>,
}

impl ResizeScene<'_, '_> {
    fn drag_matches(&self, drag: &PaneDrag, split: &PaneSplit, children: &Children) -> bool {
        if drag.direction != split.direction {
            return false;
        }
        let mut previous = None;
        for next in children
            .iter()
            .filter(|child| self.panes.is_leaf(*child) || self.splits.contains(*child))
        {
            if previous == Some(drag.previous) && next == drag.next {
                return true;
            }
            previous = Some(next);
        }
        false
    }

    fn preview(
        &self,
        event: &vmux_input::PointerUpdated,
        tab: Entity,
        hit: Vec2,
        pressed: bool,
        control: &mut ResizeControl,
        sizes: &ResizeSizes,
    ) -> bool {
        let window = event.window;
        for (entity, split, children) in &self.splits {
            if self.windows_for.get(entity) != Some(window) || !self.panes.contains(tab, entity) {
                continue;
            }
            let siblings: Vec<Entity> = children
                .iter()
                .filter(|child| self.panes.is_leaf(*child) || self.splits.contains(*child))
                .collect();
            for pair in siblings.windows(2) {
                let (previous_entity, next_entity) = (pair[0], pair[1]);
                let (Ok(previous), Ok(next)) = (
                    self.layouts.get(previous_entity),
                    self.layouts.get(next_entity),
                ) else {
                    continue;
                };
                if vmux_flex::ComputedNodeOps(previous).is_empty()
                    || vmux_flex::ComputedNodeOps(next).is_empty()
                {
                    continue;
                }
                let grip = ResizeGrip::between(split.direction, *previous, *next);
                if !ResizeGripOps(&grip).contains(hit) {
                    continue;
                }
                let icon = if pressed {
                    SystemCursorIcon::Grabbing
                } else {
                    match split.direction {
                        PaneSplitDirection::Row => SystemCursorIcon::ColResize,
                        PaneSplitDirection::Column => SystemCursorIcon::RowResize,
                    }
                };
                control.feedback.publish(window, grip, icon.into());
                if pressed {
                    if let Ok(mut capture) = control.captures.get_mut(window) {
                        let mut capture = vmux_input::PointerCaptureMut(&mut capture);
                        capture.claim(entity, MouseButton::Left);
                        capture.consume(event.native_token);
                        capture.suppress(event.sequence);
                    }
                    control.commands.entity(entity).insert(PaneDrag {
                        previous: previous_entity,
                        next: next_entity,
                        direction: split.direction,
                        start_position: match split.direction {
                            PaneSplitDirection::Row => hit.x,
                            PaneSplitDirection::Column => hit.y,
                        },
                        previous_grow: sizes
                            .nodes
                            .get(previous_entity)
                            .map_or(1.0, |node| node.flex_grow),
                        next_grow: sizes
                            .nodes
                            .get(next_entity)
                            .map_or(1.0, |node| node.flex_grow),
                    });
                }
                return true;
            }
        }
        false
    }
}

impl ResizeControl<'_, '_> {
    fn release_drag(&mut self, split: Entity, window: Option<Entity>) {
        self.commands.entity(split).remove::<PaneDrag>();
        if let Some(window) = window
            && let Ok(mut capture) = self.captures.get_mut(window)
        {
            let mut capture = vmux_input::PointerCaptureMut(&mut capture);
            if capture.owner() == Some(split) {
                capture.release(MouseButton::Left);
            }
        }
    }

    fn sample(
        &mut self,
        input: Option<vmux_input::PointerUpdated>,
        scene: &ResizeScene,
    ) -> Option<vmux_input::PointerUpdated> {
        if let Some(event) = input {
            let mut cursor = self.cursors.get_mut(event.window).ok()?;
            if event.sequence <= cursor.0 {
                return None;
            }
            cursor.0 = event.sequence;
            let captured_elsewhere = self.captures.get(event.window).is_ok_and(|capture| {
                vmux_input::PointerCaptureRef(capture)
                    .owner()
                    .is_some_and(|owner| self.drags.get(owner).is_err())
            });
            return (scene.focused.entity() == Some(event.window) && !captured_elsewhere)
                .then_some(event);
        }
        let Some(window) = scene.focused.entity() else {
            let active: Vec<Entity> = self.drags.iter().map(|(split, _)| split).collect();
            for split in active {
                self.release_drag(split, scene.windows_for.get(split));
            }
            for (window, _, _) in &scene.windows {
                self.feedback.release(window);
            }
            return None;
        };
        let (_, _, pointer) = scene.windows.get(window).ok()?;
        Some(vmux_input::PointerUpdated {
            native_token: 0,
            capture_owner: None,
            window,
            position_px: pointer.position_px,
            buttons: pointer.buttons,
            previous_buttons: pointer.buttons,
            sequence: pointer.sequence,
            motion: false,
            cancelled: pointer.cancelled,
            modifiers: pointer.modifiers,
            press_sequence: pointer.press_sequence,
            press_position_px: pointer.press_position_px,
            press_modifiers: pointer.press_modifiers,
        })
    }

    fn release(&mut self, event: &vmux_input::PointerUpdated, explicit: bool, scene: &ResizeScene) {
        let window = scene.focused.entity();
        let blocked = window.is_some_and(|window| scene.overlays.owns(window));
        let tab = scene.active.get();
        let mut focused = false;
        for (entity, native, _) in &scene.windows {
            let is_focused = Some(entity) == window && native.focused;
            focused |= is_focused;
            if !is_focused || tab.is_none() || blocked {
                self.feedback.release(entity);
            }
        }
        let mut stale = Vec::new();
        for (split, drag) in &self.drags {
            if explicit
                && scene.windows_for.get(split) == Some(event.window)
                && let Ok(mut capture) = self.captures.get_mut(event.window)
            {
                let mut capture = vmux_input::PointerCaptureMut(&mut capture);
                capture.consume(event.native_token);
                capture.suppress(event.sequence);
            }
            let current = focused
                && !blocked
                && tab.is_some_and(|tab| scene.panes.contains(tab, split))
                && scene.windows_for.get(split) == window
                && scene
                    .splits
                    .get(split)
                    .is_ok_and(|(_, split, children)| scene.drag_matches(drag, split, children));
            if !event.buttons.left || event.cancelled || !current {
                stale.push(split);
            }
        }
        for split in stale {
            self.release_drag(split, scene.windows_for.get(split));
        }
    }
}

impl ResizeSizes<'_, '_> {
    fn dragging(
        &mut self,
        window: Entity,
        tab: Entity,
        cursor: Vec2,
        scene: &ResizeScene,
        control: &mut ResizeControl,
    ) -> bool {
        for (entity, drag) in &control.drags {
            if scene.windows_for.get(entity) != Some(window) || !scene.panes.contains(tab, entity) {
                continue;
            }
            let Ok((_, split, children)) = scene.splits.get(entity) else {
                continue;
            };
            if !scene.drag_matches(drag, split, children) {
                continue;
            }
            let Some((previous, next)) = scene
                .layouts
                .get(drag.previous)
                .ok()
                .zip(scene.layouts.get(drag.next).ok())
                .filter(|(p, n)| {
                    !vmux_flex::ComputedNodeOps(p).is_empty()
                        && !vmux_flex::ComputedNodeOps(n).is_empty()
                })
            else {
                control.commands.entity(entity).remove::<PaneDrag>();
                if let Ok(mut capture) = control.captures.get_mut(window) {
                    let mut capture = vmux_input::PointerCaptureMut(&mut capture);
                    if capture.owner() == Some(entity) {
                        capture.release(MouseButton::Left);
                    }
                }
                control.feedback.release(window);
                continue;
            };
            let grip = ResizeGrip::between(split.direction, *previous, *next);
            control
                .feedback
                .publish(window, grip, SystemCursorIcon::Grabbing.into());
            let position = match split.direction {
                PaneSplitDirection::Row => cursor.x,
                PaneSplitDirection::Column => cursor.y,
            };
            let parent_size = scene
                .layouts
                .get(entity)
                .map_or(Vec2::ONE, |layout| layout.size);
            let parent_length = match split.direction {
                PaneSplitDirection::Row => parent_size.x,
                PaneSplitDirection::Column => parent_size.y,
            }
            .max(1.0);
            let pair_grow = drag.previous_grow + drag.next_grow;
            let total_grow: f32 = children
                .iter()
                .filter(|child| scene.panes.is_leaf(*child) || scene.splits.contains(*child))
                .map(|child| {
                    if child == drag.previous {
                        drag.previous_grow
                    } else if child == drag.next {
                        drag.next_grow
                    } else {
                        self.panes.get(child).map_or(1.0, |size| size.flex_grow)
                    }
                })
                .sum();
            let pair_length = if total_grow > 0.0 {
                parent_length * (pair_grow / total_grow)
            } else {
                parent_length
            }
            .max(1.0);
            let delta = (position - drag.start_position) / pair_length * pair_grow;
            let resized = PanePairSizes::from(PanePairResize {
                pane_grow: drag.previous_grow,
                sibling_grow: drag.next_grow,
                delta,
                parent_length: pair_length,
            });
            let (previous_grow, next_grow) = (resized.pane, resized.sibling);
            if let Ok(mut node) = self.nodes.get_mut(drag.previous) {
                node.flex_grow = previous_grow;
            }
            if let Ok(mut node) = self.nodes.get_mut(drag.next) {
                node.flex_grow = next_grow;
            }
            if let Ok(mut size) = self.panes.get_mut(drag.previous) {
                size.flex_grow = previous_grow;
            }
            if let Ok(mut size) = self.panes.get_mut(drag.next) {
                size.flex_grow = next_grow;
            }
            return true;
        }
        false
    }
}

#[derive(Event)]
struct PointerResize(Option<vmux_input::PointerUpdated>);

fn dispatch(messages: Res<Messages<vmux_input::PointerUpdated>>, mut commands: Commands) {
    let mut cursor = messages.get_cursor();
    for event in cursor.read(&messages) {
        commands.trigger(PointerResize(Some(*event)));
    }
    commands.trigger(PointerResize(None));
}

fn drag(
    input: On<PointerResize>,
    scene: ResizeScene,
    mut control: ResizeControl,
    mut sizes: ResizeSizes,
) {
    let explicit = input.0.is_some();
    let Some(event) = control.sample(input.0, &scene) else {
        return;
    };
    control.release(&event, explicit, &scene);
    let pressed = event.buttons.left && !event.cancelled;
    let just_pressed = explicit && pressed && !event.previous_buttons.left;
    let (Some(window), Some(tab)) = (scene.focused.entity(), scene.active.get()) else {
        return;
    };
    let Ok((_, native, _)) = scene.windows.get(window) else {
        return;
    };
    if !native.focused || scene.overlays.owns(window) {
        let active: Vec<Entity> = control.drags.iter().map(|(split, _)| split).collect();
        for split in active {
            control.release_drag(split, scene.windows_for.get(split));
        }
        return;
    }
    let Some(cursor) = event.position_px else {
        control.feedback.release(window);
        return;
    };
    let hit = if just_pressed {
        event.press_position_px.unwrap_or(cursor)
    } else {
        cursor
    };
    if pressed && sizes.dragging(window, tab, cursor, &scene, &mut control) {
        return;
    }
    if pressed && !just_pressed {
        control.feedback.release(window);
        return;
    }
    if scene.preview(&event, tab, hit, just_pressed, &mut control, &sizes) {
        return;
    }
    control.feedback.release(window);
}

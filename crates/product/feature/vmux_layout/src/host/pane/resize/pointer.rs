use bevy::{
    ecs::system::{Commands, SystemParam},
    prelude::*,
    window::{CursorIcon, SystemCursorIcon, Window},
};
use vmux_flex::prelude::*;

use super::super::{OverlayInput, Pane, PaneSplit, PaneSplitDirection};
use super::{PaneDrag, PaneSize, PointerResizeSet, ResizeGrip, ResizeGripMasks};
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
                .before(vmux_ecs::PointerSet::Route),
        )
        .add_observer(drag);
    }
}

#[derive(Component, Default)]
struct PointerCursor(u64);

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
    windows: Query<
        'w,
        's,
        (
            Entity,
            &'static Window,
            &'static vmux_ecs::input::PointerState,
        ),
    >,
    overlays: OverlayInput<'w, 's>,
    windows_for: crate::window::WindowHierarchy<'w, 's>,
    active: ActiveTabParam<'w, 's>,
    panes: crate::Hierarchy<'w, 's>,
    splits: Query<'w, 's, (Entity, &'static PaneSplit, &'static Children), With<Pane>>,
    layouts: Query<'w, 's, &'static ComputedNode>,
}

#[derive(SystemParam)]
struct ResizeControl<'w, 's> {
    drags: Query<'w, 's, (Entity, &'static PaneDrag)>,
    captures: Query<'w, 's, &'static mut vmux_ecs::input::PointerCapture, With<Window>>,
    cursors: Query<'w, 's, &'static mut PointerCursor, With<Window>>,
    commands: Commands<'w, 's>,
}

struct ReleasePaneDrag {
    split: Entity,
    window: Option<Entity>,
}

impl Command for ReleasePaneDrag {
    type Out = ();

    fn apply(self, world: &mut World) {
        if let Ok(mut split) = world.get_entity_mut(self.split) {
            split.remove::<PaneDrag>();
        }
        if let Some(window) = self.window
            && let Some(mut capture) = world.get_mut::<vmux_ecs::input::PointerCapture>(window)
            && capture.claim.owner == Some(self.split)
        {
            capture.claim.release(MouseButton::Left);
        }
    }
}

struct PublishResizeCursor {
    window: Entity,
    grip: ResizeGrip,
    icon: CursorIcon,
}

impl Command for PublishResizeCursor {
    type Out = ();

    fn apply(mut self, world: &mut World) {
        if world.get::<Window>(self.window).is_none() {
            return;
        }
        let current = world.get::<ResizeGrip>(self.window).cloned();
        let cursor = world.get::<CursorIcon>(self.window).cloned();
        self.grip.previous_cursor = match &current {
            Some(current) => current.previous_cursor.clone(),
            None => cursor.clone(),
        };
        if current.as_ref() != Some(&self.grip) {
            world.entity_mut(self.window).insert(self.grip);
        }
        if cursor.as_ref() != Some(&self.icon) {
            world.entity_mut(self.window).insert(self.icon);
        }
    }
}

struct ReleaseResizeCursor(Entity);

impl Command for ReleaseResizeCursor {
    type Out = ();

    fn apply(self, world: &mut World) {
        if world.get::<Window>(self.0).is_none() {
            return;
        }
        let Some(previous) = world
            .get::<ResizeGrip>(self.0)
            .map(|grip| grip.previous_cursor.clone())
        else {
            return;
        };
        let mut entity = world.entity_mut(self.0);
        entity.remove::<ResizeGrip>();
        if let Some(cursor) = previous {
            entity.insert(cursor);
        } else {
            entity.remove::<CursorIcon>();
        }
    }
}

#[derive(SystemParam)]
struct ResizeDrag<'w, 's> {
    nodes: Query<'w, 's, &'static mut Node, Without<vmux_ecs::WindowOverlay>>,
    panes: Query<'w, 's, &'static mut PaneSize>,
    commands: Commands<'w, 's>,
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
        event: &vmux_ecs::input::PointerUpdated,
        tab: Entity,
        hit: Vec2,
        pressed: bool,
        control: &mut ResizeControl,
        resize: &mut ResizeDrag,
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
                if NodeRect::from(previous).is_empty() || NodeRect::from(next).is_empty() {
                    continue;
                }
                let grip = ResizeGrip::between(split.direction, *previous, *next);
                if !NodeRect::from(grip.bounds).contains(hit) {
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
                resize.commands.queue(PublishResizeCursor {
                    window,
                    grip,
                    icon: icon.into(),
                });
                if pressed {
                    if let Ok(mut capture) = control.captures.get_mut(window) {
                        capture.claim.claim(entity, MouseButton::Left);
                        if event.native_token != 0 {
                            capture.consumed.push(event.native_token);
                        }
                        capture.suppressed.push(event.sequence);
                    }
                    control.commands.entity(entity).insert(PaneDrag {
                        previous: previous_entity,
                        next: next_entity,
                        direction: split.direction,
                        start_position: match split.direction {
                            PaneSplitDirection::Row => hit.x,
                            PaneSplitDirection::Column => hit.y,
                        },
                        previous_grow: resize
                            .nodes
                            .get(previous_entity)
                            .map_or(1.0, |node| node.flex_grow),
                        next_grow: resize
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
    fn sample(
        &mut self,
        input: Option<vmux_ecs::input::PointerUpdated>,
        scene: &ResizeScene,
    ) -> Option<vmux_ecs::input::PointerUpdated> {
        if let Some(event) = input {
            let mut cursor = self.cursors.get_mut(event.window).ok()?;
            if event.sequence <= cursor.0 {
                return None;
            }
            cursor.0 = event.sequence;
            let captured_elsewhere = self.captures.get(event.window).is_ok_and(|capture| {
                capture
                    .claim
                    .owner
                    .is_some_and(|owner| self.drags.get(owner).is_err())
            });
            return (scene.overlays.focused.entity() == Some(event.window) && !captured_elsewhere)
                .then_some(event);
        }
        let Some(window) = scene.overlays.focused.entity() else {
            for (split, _) in &self.drags {
                self.commands.queue(ReleasePaneDrag {
                    split,
                    window: scene.windows_for.get(split),
                });
            }
            for (window, _, _) in &scene.windows {
                self.commands.queue(ReleaseResizeCursor(window));
            }
            return None;
        };
        let (_, _, pointer) = scene.windows.get(window).ok()?;
        Some(vmux_ecs::input::PointerUpdated {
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

    fn release(
        &mut self,
        event: &vmux_ecs::input::PointerUpdated,
        explicit: bool,
        scene: &ResizeScene,
    ) {
        let window = scene.overlays.focused.entity();
        let blocked = window.is_some_and(|w| scene.overlays.owns(w));
        let tab = scene.active.get();
        let mut focused = false;
        for (entity, native, _) in &scene.windows {
            let is_focused = Some(entity) == window && native.focused;
            focused |= is_focused;
            if !is_focused || tab.is_none() || blocked {
                self.commands.queue(ReleaseResizeCursor(entity));
            }
        }
        for (split, drag) in &self.drags {
            if explicit
                && scene.windows_for.get(split) == Some(event.window)
                && let Ok(mut capture) = self.captures.get_mut(event.window)
            {
                if event.native_token != 0 {
                    capture.consumed.push(event.native_token);
                }
                capture.suppressed.push(event.sequence);
            }
            let current = focused
                && !blocked
                && tab.is_some_and(|t| scene.panes.contains(t, split))
                && scene.windows_for.get(split) == window
                && scene
                    .splits
                    .get(split)
                    .is_ok_and(|(_, s, c)| scene.drag_matches(drag, s, c));
            if !event.buttons.left || event.cancelled || !current {
                self.commands.queue(ReleasePaneDrag {
                    split,
                    window: scene.windows_for.get(split),
                });
            }
        }
    }
}

impl ResizeDrag<'_, '_> {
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
                .filter(|(p, n)| !NodeRect::from(*p).is_empty() && !NodeRect::from(*n).is_empty())
            else {
                control.commands.entity(entity).remove::<PaneDrag>();
                if let Ok(mut capture) = control.captures.get_mut(window)
                    && capture.claim.owner == Some(entity)
                {
                    capture.claim.release(MouseButton::Left);
                }
                self.commands.queue(ReleaseResizeCursor(window));
                continue;
            };
            let grip = ResizeGrip::between(split.direction, *previous, *next);
            self.commands.queue(PublishResizeCursor {
                window,
                grip,
                icon: SystemCursorIcon::Grabbing.into(),
            });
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
            let (previous_grow, next_grow) = super::command::PaneSizer::clamped_pair(
                drag.previous_grow,
                drag.next_grow,
                delta,
                pair_length,
            );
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
struct PointerResize(Option<vmux_ecs::input::PointerUpdated>);

fn dispatch(messages: Res<Messages<vmux_ecs::input::PointerUpdated>>, mut commands: Commands) {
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
    mut resize: ResizeDrag,
) {
    let explicit = input.0.is_some();
    let Some(event) = control.sample(input.0, &scene) else {
        return;
    };
    control.release(&event, explicit, &scene);
    let pressed = event.buttons.left && !event.cancelled;
    let just_pressed = explicit && pressed && !event.previous_buttons.left;
    let (Some(window), Some(tab)) = (scene.overlays.focused.entity(), scene.active.get()) else {
        return;
    };
    let Ok((_, native, _)) = scene.windows.get(window) else {
        return;
    };
    if !native.focused || scene.overlays.owns(window) {
        for (split, _) in &control.drags {
            control.commands.queue(ReleasePaneDrag {
                split,
                window: scene.windows_for.get(split),
            });
        }
        return;
    }
    let Some(cursor) = event.position_px else {
        resize.commands.queue(ReleaseResizeCursor(window));
        return;
    };
    let hit = if just_pressed {
        event.press_position_px.unwrap_or(cursor)
    } else {
        cursor
    };
    if pressed && resize.dragging(window, tab, cursor, &scene, &mut control) {
        return;
    }
    if pressed && !just_pressed {
        resize.commands.queue(ReleaseResizeCursor(window));
        return;
    }
    if scene.preview(&event, tab, hit, just_pressed, &mut control, &mut resize) {
        return;
    }
    resize.commands.queue(ReleaseResizeCursor(window));
}

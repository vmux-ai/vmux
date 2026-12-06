use std::collections::HashSet;
use std::time::Duration;

use bevy::ecs::schedule::ApplyDeferred;
use bevy::prelude::*;
use bevy::window::WindowResized;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_flex::prelude::*;
use vmux_ui::motion::Motion;

use crate::host::zoom::PaneZoomTransition;
use crate::pane::Pane;
use crate::pane::resize::PaneDrag;
use crate::stack::Stack;
use crate::tab::TabHierarchy;
use crate::toggle::LayoutTransition;
use crate::window::WindowHierarchy;

pub(super) struct MotionPlugin;

struct StackAnimation;

impl Plugin for MotionPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DeadlinePlugin::<StackAnimation>::default())
            .add_message::<WindowResized>()
            .add_systems(
                PostUpdate,
                (animate_frames, ApplyDeferred)
                    .chain()
                    .in_set(StackMotionSet)
                    .after(LayoutSystems::Layout),
            );
    }
}

#[derive(Component, Clone, Copy)]
pub struct StackRect(pub ComputedNode);

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StackMotionSet;

#[derive(Component, Clone, Copy)]
pub(super) struct RectMotion {
    pub(super) from: ComputedNode,
    pub(super) target: ComputedNode,
    pub(super) started: Duration,
    pub(super) window: Option<Entity>,
}

impl RectMotion {
    const DURATION: f32 = Motion::LAYOUT_MS as f32 / 1000.0;

    fn matches(&self, target: &ComputedNode) -> bool {
        self.target.center.distance(target.center) < 0.01
            && self.target.size.distance(target.size) < 0.01
    }

    pub(super) fn value(&self, now: Duration) -> (ComputedNode, bool) {
        let linear =
            (now.saturating_sub(self.started).as_secs_f32() / Self::DURATION).clamp(0.0, 1.0);
        let progress = linear * linear * (3.0 - 2.0 * linear);
        let mut node = self.target;
        node.center = self.from.center.lerp(self.target.center, progress);
        node.size = self.from.size.lerp(self.target.size, progress);
        (node, linear >= 1.0)
    }
}

fn animate_frames(
    time: Res<Time>,
    clock: Res<Clock>,
    stacks: Query<
        (
            Entity,
            &ComputedNode,
            &ChildOf,
            Option<&StackRect>,
            Option<&RectMotion>,
        ),
        With<Stack>,
    >,
    panes: Query<&ComputedNode, With<Pane>>,
    hierarchy: WindowHierarchy,
    tabs: TabHierarchy,
    toggling: Query<(), With<LayoutTransition>>,
    zooming: Query<(), With<PaneZoomTransition>>,
    dragging: Query<(), With<PaneDrag>>,
    mut finished_toggles: RemovedComponents<LayoutTransition>,
    mut finished_zooms: RemovedComponents<PaneZoomTransition>,
    mut resized: MessageReader<WindowResized>,
    mut commands: Commands,
) {
    let changed_windows = resized
        .read()
        .map(|event| event.window)
        .collect::<HashSet<_>>();
    let finished_windows = finished_toggles.read().collect::<HashSet<_>>();
    let finished_tabs = finished_zooms.read().collect::<HashSet<_>>();
    let dragging_pane = !dragging.is_empty();
    for (stack, computed, parent, previous, running) in &stacks {
        let target = *panes.get(parent.parent()).unwrap_or(computed);
        if target.is_empty() {
            if previous.is_some_and(|previous| previous.0.is_empty()) && running.is_none() {
                continue;
            }
            commands
                .entity(stack)
                .insert(StackRect(target))
                .remove::<(RectMotion, Deadline<StackAnimation>)>();
            continue;
        }
        let window = hierarchy.get(stack);
        let direct = dragging_pane
            || previous.is_none_or(|previous| previous.0.is_empty())
            || window.is_some_and(|window| {
                toggling.contains(window)
                    || finished_windows.contains(&window)
                    || changed_windows.contains(&window)
            })
            || tabs
                .entity(stack)
                .is_some_and(|tab| zooming.contains(tab) || finished_tabs.contains(&tab));
        if direct {
            commands
                .entity(stack)
                .insert(StackRect(target))
                .remove::<(RectMotion, Deadline<StackAnimation>)>();
            continue;
        }
        let previous = previous.unwrap().0;
        let changed = previous.center.distance(target.center) >= 0.01
            || previous.size.distance(target.size) >= 0.01;
        let motion = match running {
            Some(running) if running.window == window && running.matches(&target) => *running,
            Some(running) => RectMotion {
                from: running.value(time.elapsed()).0,
                target,
                started: time.elapsed(),
                window,
            },
            None if changed => RectMotion {
                from: previous,
                target,
                started: time.elapsed(),
                window,
            },
            None => {
                commands.entity(stack).remove::<Deadline<StackAnimation>>();
                continue;
            }
        };
        let (node, complete) = motion.value(time.elapsed());
        commands.entity(stack).insert(StackRect(node));
        if complete {
            commands
                .entity(stack)
                .remove::<(RectMotion, Deadline<StackAnimation>)>();
        } else {
            commands.entity(stack).insert((
                motion,
                Deadline::<StackAnimation>::after(&clock, Duration::from_millis(8)),
            ));
        }
    }
}

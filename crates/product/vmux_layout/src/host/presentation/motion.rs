use std::collections::HashSet;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use bevy_time::prelude::*;
use bevy_window::WindowResized;
pub use vmux_contract::layout::StackRect;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_flex::prelude::*;
use vmux_ui::motion::Motion;

use crate::host::zoom::PaneZoomTransition;
use crate::pane::{Pane, PaneDrag, PaneSplitDirection, SplitEntrance};
use crate::stack::Stack;
use crate::tab::TabHierarchy;
use crate::toggle::LayoutTransition;
use crate::window::WindowHierarchy;

const ENTRANCE_SEED_PX: f32 = 4.0;
const MOTION_DURATION_SECS: f32 = Motion::LAYOUT_MS as f32 / 1000.0;

pub(super) struct MotionPlugin;

struct StackAnimation;

impl Plugin for MotionPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DeadlinePlugin::<StackAnimation>::default())
            .add_message::<WindowResized>()
            .add_message::<MotionSuppression>()
            .configure_sets(
                PostUpdate,
                StackMotionSet
                    .in_set(vmux_ecs::LayoutSet::StackMotion)
                    .after(LayoutSystems::Layout),
            )
            .configure_sets(
                PostUpdate,
                (MotionPhase::Start, MotionPhase::Step)
                    .chain()
                    .in_set(StackMotionSet),
            )
            .add_systems(
                PostUpdate,
                (collect_suppressions, start, ApplyDeferred)
                    .chain()
                    .in_set(MotionPhase::Start),
            )
            .add_systems(
                PostUpdate,
                (step, ApplyDeferred).chain().in_set(MotionPhase::Step),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StackMotionSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum MotionPhase {
    Start,
    Step,
}

#[derive(Component, Clone, Copy)]
pub(super) struct RectMotion {
    pub(super) from: ComputedNode,
    pub(super) target: ComputedNode,
    pub(super) started: Duration,
    pub(super) window: Option<Entity>,
}

#[derive(Message, Default)]
struct MotionSuppression {
    dragging: bool,
    windows: HashSet<Entity>,
    tabs: HashSet<Entity>,
}

fn collect_suppressions(
    toggling: Query<Entity, With<LayoutTransition>>,
    zooming: Query<Entity, With<PaneZoomTransition>>,
    dragging: Query<(), With<PaneDrag>>,
    mut finished_toggles: RemovedComponents<LayoutTransition>,
    mut finished_zooms: RemovedComponents<PaneZoomTransition>,
    mut resized: MessageReader<WindowResized>,
    mut suppressions: MessageWriter<MotionSuppression>,
) {
    let mut windows = HashSet::new();
    windows.extend(toggling.iter());
    windows.extend(finished_toggles.read());
    windows.extend(resized.read().map(|event| event.window));
    let mut tabs = HashSet::new();
    tabs.extend(zooming.iter());
    tabs.extend(finished_zooms.read());
    suppressions.write(MotionSuppression {
        dragging: !dragging.is_empty(),
        windows,
        tabs,
    });
}

fn start(
    time: Res<Time>,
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
    panes: Query<(&ComputedNode, Option<&SplitEntrance>), With<Pane>>,
    hierarchy: WindowHierarchy,
    tabs: TabHierarchy,
    mut suppressions: MessageReader<MotionSuppression>,
    mut commands: Commands,
) {
    let suppression = suppressions.read().last();
    let now = time.elapsed();
    for (stack, computed, parent, previous, running) in &stacks {
        let pane_entity = parent.parent();
        let (target, entrance) = panes
            .get(pane_entity)
            .map(|(node, entrance)| (*node, entrance.copied()))
            .unwrap_or((*computed, None));
        if NodeRect::from(target).is_empty() {
            if previous.is_some_and(|previous| NodeRect::from(previous.0).is_empty())
                && running.is_none()
            {
                continue;
            }
            commands
                .entity(stack)
                .insert(StackRect(target))
                .remove::<(RectMotion, Deadline<StackAnimation>)>();
            continue;
        }
        let window = hierarchy.get(stack);
        let suppressed = suppression.is_some_and(|sup| {
            sup.dragging
                || window.is_some_and(|window| sup.windows.contains(&window))
                || tabs
                    .entity(stack)
                    .is_some_and(|tab| sup.tabs.contains(&tab))
        });
        if entrance.is_some() {
            commands.entity(pane_entity).remove::<SplitEntrance>();
        }
        let start_rect = if suppressed {
            None
        } else if let Some(prev) = previous.filter(|p| !NodeRect::from(p.0).is_empty()) {
            Some(prev.0)
        } else {
            entrance.map(|e| {
                let mut from = target;
                let sign = if e.before { -1.0 } else { 1.0 };
                match e.direction {
                    PaneSplitDirection::Row => {
                        let w = target.size.x.min(ENTRANCE_SEED_PX);
                        from.size.x = w;
                        from.center.x = target.center.x + sign * (target.size.x - w) * 0.5;
                    }
                    PaneSplitDirection::Column => {
                        let h = target.size.y.min(ENTRANCE_SEED_PX);
                        from.size.y = h;
                        from.center.y = target.center.y + sign * (target.size.y - h) * 0.5;
                    }
                }
                from
            })
        };
        let Some(from) = start_rect else {
            commands
                .entity(stack)
                .insert(StackRect(target))
                .remove::<(RectMotion, Deadline<StackAnimation>)>();
            continue;
        };
        let changed =
            from.center.distance(target.center) >= 0.01 || from.size.distance(target.size) >= 0.01;
        match running {
            Some(r)
                if r.window == window
                    && r.target.center.distance(target.center) < 0.01
                    && r.target.size.distance(target.size) < 0.01 => {}
            Some(r) => {
                let t = (now.saturating_sub(r.started).as_secs_f32() / MOTION_DURATION_SECS)
                    .clamp(0.0, 1.0);
                let p = t * t * (3.0 - 2.0 * t);
                let mut sampled = r.target;
                sampled.center = r.from.center.lerp(r.target.center, p);
                sampled.size = r.from.size.lerp(r.target.size, p);
                commands.entity(stack).insert(RectMotion {
                    from: sampled,
                    target,
                    started: now,
                    window,
                });
            }
            None if changed => {
                commands.entity(stack).insert(RectMotion {
                    from,
                    target,
                    started: now,
                    window,
                });
            }
            None => {
                commands.entity(stack).remove::<Deadline<StackAnimation>>();
            }
        }
    }
}

fn step(
    time: Res<Time>,
    clock: Res<Clock>,
    motions: Populated<(Entity, &RectMotion)>,
    mut commands: Commands,
) {
    let now = time.elapsed();
    for (stack, motion) in &motions {
        let linear = (now.saturating_sub(motion.started).as_secs_f32() / MOTION_DURATION_SECS)
            .clamp(0.0, 1.0);
        let progress = linear * linear * (3.0 - 2.0 * linear);
        let mut node = motion.target;
        node.center = motion.from.center.lerp(motion.target.center, progress);
        node.size = motion.from.size.lerp(motion.target.size, progress);
        commands.entity(stack).insert(StackRect(node));
        if linear >= 1.0 {
            commands
                .entity(stack)
                .remove::<(RectMotion, Deadline<StackAnimation>)>();
        } else {
            commands
                .entity(stack)
                .insert(Deadline::<StackAnimation>::after(
                    &clock,
                    Duration::from_millis(8),
                ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::presentation::PresentationPlugin;
    use bevy_math::prelude::*;
    use vmux_ecs::time::TimePlugin;

    #[test]
    fn newly_split_pane_animates_in_from_its_split_edge_and_consumes_entrance() {
        let target = ComputedNode {
            center: Vec2::new(750.0, 400.0),
            size: Vec2::new(500.0, 800.0),
            ..Default::default()
        };
        for (direction, before, expected_center, expected_size) in [
            (
                PaneSplitDirection::Row,
                false,
                Vec2::new(998.0, 400.0),
                Vec2::new(4.0, 800.0),
            ),
            (
                PaneSplitDirection::Row,
                true,
                Vec2::new(502.0, 400.0),
                Vec2::new(4.0, 800.0),
            ),
            (
                PaneSplitDirection::Column,
                false,
                Vec2::new(750.0, 798.0),
                Vec2::new(500.0, 4.0),
            ),
            (
                PaneSplitDirection::Column,
                true,
                Vec2::new(750.0, 2.0),
                Vec2::new(500.0, 4.0),
            ),
        ] {
            let mut app = App::new();
            app.add_plugins((
                (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
                TimePlugin,
                PresentationPlugin,
            ));
            let pane = app
                .world_mut()
                .spawn((Pane, target, SplitEntrance { direction, before }))
                .id();
            let stack = app
                .world_mut()
                .spawn((Stack::default(), target, ChildOf(pane)))
                .id();

            app.update();

            assert!(app.world().get::<SplitEntrance>(pane).is_none());
            let motion = app
                .world()
                .get::<RectMotion>(stack)
                .expect("split pane should start entrance motion");
            assert!(motion.from.center.distance(expected_center) < 0.01);
            assert!(motion.from.size.distance(expected_size) < 0.01);
            assert!(motion.target.center.distance(target.center) < 0.01);
            assert!(motion.target.size.distance(target.size) < 0.01);
        }
    }
}

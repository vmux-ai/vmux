use bevy::prelude::Commands;
use bevy::{
    ecs::{
        entity::MapEntities, lifecycle::HookContext, relationship::Relationship,
        system::SystemParam, world::DeferredWorld,
    },
    prelude::*,
};
use moonshine_save::prelude::*;
use vmux_ecs::store::StoreAppExt;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_flex::prelude::*;
use vmux_history::LastActivatedAt;

use crate::{
    active_pane::FocusedStack,
    pane::{FocusRequest, OpenRequest, Pane, PaneSize, PaneSplit, ToggleZoomRequest},
    stack::{ActiveTabParam, LayoutFocus},
    tab::Tab,
};

use super::{command::LayoutRequestSet, pane::ArrangementSet, store::LayoutRestoreCommitted};

pub(crate) struct PaneZoomPlugin;

pub(super) struct PaneZoomAnimation;

impl Plugin for PaneZoomPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DeadlinePlugin::<PaneZoomAnimation>::default())
            .register_stored::<Zoomed>()
            .register_type::<Vec<Entity>>()
            .add_message::<FocusRequest>()
            .add_message::<OpenRequest>()
            .add_message::<ToggleZoomRequest>()
            .add_message::<LayoutRestoreCommitted>()
            .add_systems(
                Update,
                handle_command
                    .in_set(LayoutRequestSet::Prepare)
                    .before(ArrangementSet),
            )
            .add_systems(
                PostUpdate,
                (
                    clear_on_pane_removal,
                    restore_on_commit,
                    ApplyDeferred,
                    sync_visibility,
                    animate,
                )
                    .chain()
                    .before(LayoutSystems::Layout),
            );
    }
}

#[derive(Component, Reflect, MapEntities, Clone, Debug, PartialEq, Eq)]
#[reflect(Component, MapEntities)]
#[type_path = "vmux_desktop::layout::pane"]
#[require(Save)]
#[component(on_remove = on_zoomed_remove)]
pub struct Zoomed {
    #[entities]
    pub leaf: Entity,
    #[entities]
    pub hidden: Vec<Entity>,
}

fn on_zoomed_remove(mut world: DeferredWorld, ctx: HookContext) {
    let Some(zoomed) = world.get::<Zoomed>(ctx.entity) else {
        return;
    };
    if world.get::<PaneZoomTransition>(ctx.entity).is_some() {
        return;
    }
    let leaf = zoomed.leaf;
    let hidden = zoomed.hidden.clone();
    let mut split_entities = Vec::new();
    for &entity in &hidden {
        if let Some(parent) = world.get::<ChildOf>(entity).map(Relationship::get)
            && world.get::<PaneSplit>(parent).is_some()
            && !split_entities.contains(&parent)
        {
            split_entities.push(parent);
        }
    }
    let mut current = leaf;
    while current != ctx.entity {
        let Some(parent) = world.get::<ChildOf>(current).map(Relationship::get) else {
            break;
        };
        if world.get::<PaneSplit>(parent).is_some() && !split_entities.contains(&parent) {
            split_entities.push(parent);
        }
        current = parent;
    }
    for entity in hidden {
        let flex_grow = world
            .get::<PaneSize>(entity)
            .map(|size| size.flex_grow)
            .unwrap_or(1.0);
        if let Some(mut node) = world.get_mut::<Node>(entity) {
            node.display = Display::Flex;
            node.flex_grow = flex_grow;
        }
    }
    let gap = world
        .get_resource::<crate::settings::LayoutSettings>()
        .map(|settings| settings.pane.gap)
        .filter(|gap| *gap > 0.0)
        .unwrap_or(crate::event::PANE_GAP_PX);
    for entity in split_entities {
        let Some(direction) = world.get::<PaneSplit>(entity).map(|split| split.direction) else {
            continue;
        };
        if let Some(mut node) = world.get_mut::<Node>(entity) {
            let gaps = direction.gaps(gap);
            node.column_gap = gaps.column_gap;
            node.row_gap = gaps.row_gap;
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct PaneZoomWeight {
    entity: Entity,
    start: f32,
    end: f32,
}

#[derive(Clone, Copy, Debug)]
struct PaneZoomGap {
    entity: Entity,
    direction: crate::pane::PaneSplitDirection,
    start: f32,
    end: f32,
}

#[derive(Component, Debug)]
pub(super) struct PaneZoomTransition {
    leaf: Entity,
    hidden: Vec<Entity>,
    weights: Vec<PaneZoomWeight>,
    gaps: Vec<PaneZoomGap>,
    target_zoomed: bool,
    elapsed: f32,
    started: std::time::Duration,
}

impl PaneZoomTransition {
    const DURATION: f32 = vmux_ui::motion::Motion::LAYOUT_MS as f32 / 1000.0;
}

struct PaneZoomTransitionMut<'a>(&'a mut PaneZoomTransition);

impl PaneZoomTransitionMut<'_> {
    fn progress(&mut self, now: std::time::Duration) -> f32 {
        self.0.elapsed = now
            .saturating_sub(self.0.started)
            .as_secs_f32()
            .min(PaneZoomTransition::DURATION);
        let linear = self.0.elapsed / PaneZoomTransition::DURATION;
        linear * linear * (3.0 - 2.0 * linear)
    }

    fn complete(&self) -> bool {
        self.0.elapsed >= PaneZoomTransition::DURATION
    }

    fn value(start: f32, end: f32, progress: f32) -> f32 {
        start + (end - start) * progress
    }
}

fn clear_on_pane_removal(
    mut removed: RemovedComponents<Pane>,
    splits: Query<(), With<PaneSplit>>,
    active_stack: FocusedStack,
    zoomed: Query<(Entity, &Zoomed)>,
    mut commands: Commands,
) {
    let removed: Vec<Entity> = removed.read().collect();
    let active_stack = active_stack.as_ref();
    for (tab, zoomed) in &zoomed {
        let removed_leaf = removed.contains(&zoomed.leaf);
        let split_leaf = splits.contains(zoomed.leaf);
        let focused_elsewhere = active_stack.is_some_and(|active| {
            active.tab == Some(tab) && active.pane.is_some_and(|pane| pane != zoomed.leaf)
        });
        if removed_leaf || split_leaf || focused_elsewhere {
            commands
                .entity(tab)
                .remove::<(PaneZoomTransition, Deadline<PaneZoomAnimation>)>();
            commands.entity(tab).remove::<Zoomed>();
        }
    }
}

#[derive(SystemParam)]
struct ZoomLayout<'w, 's> {
    parents: Query<'w, 's, &'static ChildOf>,
    children: Query<'w, 's, &'static Children>,
    splits: Query<'w, 's, &'static PaneSplit>,
    pane_sizes: Query<'w, 's, &'static PaneSize>,
    nodes: Query<'w, 's, &'static mut Node>,
    settings: Option<Res<'w, crate::settings::LayoutSettings>>,
}

impl ZoomLayout<'_, '_> {
    fn tab_of(
        &self,
        leaf: Entity,
        tabs: &Query<(Entity, &LastActivatedAt), With<Tab>>,
    ) -> Option<Entity> {
        let mut current = leaf;
        loop {
            if tabs.get(current).is_ok() {
                return Some(current);
            }
            current = self.parents.get(current).ok()?.get();
        }
    }

    fn siblings_to_hide(&self, leaf: Entity, tab: Entity) -> Vec<Entity> {
        let mut hidden = Vec::new();
        let mut current = leaf;
        while current != tab {
            let Ok(parent) = self.parents.get(current).map(Relationship::get) else {
                break;
            };
            if self.splits.get(parent).is_ok()
                && let Ok(children) = self.children.get(parent)
            {
                for child in children.iter() {
                    if child != current {
                        hidden.push(child);
                    }
                }
            }
            current = parent;
        }
        hidden
    }

    fn transition(
        &mut self,
        leaf: Entity,
        hidden: Vec<Entity>,
        target_zoomed: bool,
        started: std::time::Duration,
    ) -> PaneZoomTransition {
        let mut weights = Vec::with_capacity(hidden.len());
        let mut split_entities = Vec::new();
        for &entity in &hidden {
            let restore = self
                .pane_sizes
                .get(entity)
                .map_or(1.0, |size| size.flex_grow);
            if let Ok(mut node) = self.nodes.get_mut(entity) {
                node.display = Display::Flex;
                weights.push(PaneZoomWeight {
                    entity,
                    start: node.flex_grow,
                    end: if target_zoomed { 0.0 } else { restore },
                });
            }
            if let Ok(parent) = self.parents.get(entity).map(Relationship::get)
                && self.splits.contains(parent)
                && !split_entities.contains(&parent)
            {
                split_entities.push(parent);
            }
        }
        let gap = self
            .settings
            .as_deref()
            .map_or(crate::event::PANE_GAP_PX, |settings| settings.pane.gap);
        let gaps = split_entities
            .into_iter()
            .filter_map(|entity| {
                let direction = self.splits.get(entity).ok()?.direction;
                let node = self.nodes.get_mut(entity).ok()?;
                let start = match match direction {
                    crate::pane::PaneSplitDirection::Row => node.column_gap,
                    crate::pane::PaneSplitDirection::Column => node.row_gap,
                } {
                    Val::Px(value) => value,
                    _ => gap,
                };
                Some(PaneZoomGap {
                    entity,
                    direction,
                    start,
                    end: if target_zoomed { 0.0 } else { gap },
                })
            })
            .collect();
        PaneZoomTransition {
            leaf,
            hidden,
            weights,
            gaps,
            target_zoomed,
            elapsed: 0.0,
            started,
        }
    }
}

#[derive(SystemParam)]
struct ZoomVisibility<'w, 's> {
    parents: Query<'w, 's, &'static ChildOf>,
    splits: Query<'w, 's, &'static PaneSplit>,
    nodes: Query<'w, 's, &'static mut Node>,
}

impl ZoomVisibility<'_, '_> {
    fn apply_hidden(&mut self, hidden: &[Entity]) {
        let mut split_entities = Vec::new();
        for &entity in hidden {
            if let Ok(mut node) = self.nodes.get_mut(entity) {
                node.flex_grow = 0.0;
                node.display = Display::None;
            }
            if let Ok(parent) = self.parents.get(entity).map(Relationship::get)
                && self.splits.contains(parent)
                && !split_entities.contains(&parent)
            {
                split_entities.push(parent);
            }
        }
        for split_entity in split_entities {
            let Ok(direction) = self.splits.get(split_entity).map(|s| s.direction) else {
                continue;
            };
            if let Ok(mut node) = self.nodes.get_mut(split_entity) {
                match direction {
                    crate::pane::PaneSplitDirection::Row => node.column_gap = Val::Px(0.0),
                    crate::pane::PaneSplitDirection::Column => node.row_gap = Val::Px(0.0),
                }
            }
        }
    }
}

fn handle_command(
    time: Res<Time>,
    mut focus_requests: MessageReader<FocusRequest>,
    mut open_requests: MessageReader<OpenRequest>,
    mut toggle_requests: MessageReader<ToggleZoomRequest>,
    tabs: Query<(Entity, &LastActivatedAt), With<Tab>>,
    active_tab: ActiveTabParam,
    focus: LayoutFocus,
    zoomed: Query<&Zoomed>,
    transitions: Query<&PaneZoomTransition>,
    mut layout: ZoomLayout,
    mut commands: Commands,
) {
    let focus_requested = focus_requests.read().count() > 0;
    let open_requested = open_requests.read().count() > 0;
    let unzoom_only = focus_requested || open_requested;
    let toggle_count = toggle_requests.read().count();
    if !unzoom_only && toggle_count == 0 {
        return;
    }
    let (_, active_pane, _) = focus.resolve(active_tab.get());
    let Some(active_pane) = active_pane else {
        return;
    };
    let Some(tab) = layout.tab_of(active_pane, &tabs) else {
        return;
    };

    let transition = transitions.get(tab).ok();
    let existing_zoom = zoomed.get(tab).ok();
    let current_target = transition
        .map(|transition| transition.target_zoomed)
        .unwrap_or(existing_zoom.is_some());
    let target_zoomed = if unzoom_only {
        false
    } else if toggle_count.is_multiple_of(2) {
        current_target
    } else {
        !current_target
    };
    if target_zoomed == current_target && transition.is_none() {
        return;
    }
    let (leaf, hidden) = transition
        .map(|transition| (transition.leaf, transition.hidden.clone()))
        .or_else(|| {
            zoomed
                .get(tab)
                .ok()
                .map(|zoomed| (zoomed.leaf, zoomed.hidden.clone()))
        })
        .unwrap_or_else(|| (active_pane, layout.siblings_to_hide(active_pane, tab)));
    if hidden.is_empty() {
        return;
    }
    let transition = layout.transition(leaf, hidden.clone(), target_zoomed, time.elapsed());
    let mut tab = commands.entity(tab);
    tab.insert(transition);
    if target_zoomed {
        tab.insert(Zoomed { leaf, hidden });
    } else {
        tab.remove::<Zoomed>();
    }
}

fn restore_on_commit(
    mut committed: MessageReader<LayoutRestoreCommitted>,
    zoomed: Query<(Entity, &Zoomed)>,
    panes: Query<(), (With<Pane>, Without<PaneSplit>)>,
    children: Query<&Children>,
    mut visibility: ZoomVisibility,
    mut commands: Commands,
) {
    if committed.read().count() == 0 {
        return;
    }
    for (tab, zoom) in &zoomed {
        if !panes.contains(zoom.leaf) {
            commands.entity(tab).remove::<Zoomed>();
            continue;
        }
        let mut hidden = Vec::new();
        let mut current = zoom.leaf;
        while current != tab {
            let Ok(parent) = visibility.parents.get(current).map(Relationship::get) else {
                break;
            };
            if visibility.splits.contains(parent)
                && let Ok(list) = children.get(parent)
            {
                for child in list.iter() {
                    if child != current {
                        hidden.push(child);
                    }
                }
            }
            current = parent;
        }
        if hidden.is_empty() {
            commands.entity(tab).remove::<Zoomed>();
            continue;
        }
        visibility.apply_hidden(&hidden);
        commands.entity(zoom.leaf).insert(LastActivatedAt::now());
        commands.entity(tab).insert(Zoomed {
            leaf: zoom.leaf,
            hidden,
        });
    }
}

fn sync_visibility(
    zoomed: Query<(Entity, &Zoomed), Added<Zoomed>>,
    transitions: Query<(), With<PaneZoomTransition>>,
    mut visibility: ZoomVisibility,
) {
    for (tab, zoomed) in &zoomed {
        if transitions.contains(tab) {
            continue;
        }
        visibility.apply_hidden(&zoomed.hidden);
    }
}

fn animate(
    time: Res<Time>,
    clock: Res<Clock>,
    mut transitions: Query<(Entity, &mut PaneZoomTransition)>,
    mut nodes: Query<&mut Node>,
    mut commands: Commands,
) {
    for (tab, mut transition) in &mut transitions {
        let progress = PaneZoomTransitionMut(&mut transition).progress(time.elapsed());
        for weight in &transition.weights {
            if let Ok(mut node) = nodes.get_mut(weight.entity) {
                node.display = Display::Flex;
                node.flex_grow = PaneZoomTransitionMut::value(weight.start, weight.end, progress);
            }
        }
        for gap in &transition.gaps {
            let Ok(mut node) = nodes.get_mut(gap.entity) else {
                continue;
            };
            let value = Val::Px(PaneZoomTransitionMut::value(gap.start, gap.end, progress));
            match gap.direction {
                crate::pane::PaneSplitDirection::Row => node.column_gap = value,
                crate::pane::PaneSplitDirection::Column => node.row_gap = value,
            }
        }
        if PaneZoomTransitionMut(&mut transition).complete() {
            if transition.target_zoomed {
                for entity in &transition.hidden {
                    if let Ok(mut node) = nodes.get_mut(*entity) {
                        node.flex_grow = 0.0;
                        node.display = Display::None;
                    }
                }
            }
            commands
                .entity(tab)
                .remove::<(PaneZoomTransition, Deadline<PaneZoomAnimation>)>();
        } else {
            commands
                .entity(tab)
                .insert(Deadline::<PaneZoomAnimation>::after(
                    &clock,
                    std::time::Duration::from_millis(16),
                ));
        }
    }
}

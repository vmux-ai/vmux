use bevy::{
    ecs::{
        entity::MapEntities, lifecycle::HookContext, relationship::Relationship,
        world::DeferredWorld,
    },
    prelude::*,
};
use moonshine_save::prelude::*;
use vmux_ecs::store::StoreAppExt;
use vmux_ecs::time::DeadlinePlugin;
use vmux_flex::prelude::*;

use crate::pane::{FocusRequest, OpenRequest, PaneSize, PaneSplit, ToggleZoomRequest};

use super::{command::LayoutRequestSet, pane::ArrangementSet, store::LayoutRestoreCommitted};

mod animate;
mod command;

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
                (command::toggle_zoom, command::unzoom_on_request)
                    .chain()
                    .in_set(LayoutRequestSet::Prepare)
                    .before(ArrangementSet),
            )
            .add_systems(
                PostUpdate,
                (
                    animate::clear_on_pane_removal,
                    animate::restore_on_commit,
                    ApplyDeferred,
                    animate::sync_visibility,
                    animate::animate,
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

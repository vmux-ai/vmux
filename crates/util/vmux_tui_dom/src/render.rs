use std::collections::{HashMap, HashSet};
use std::task::Waker;

use bevy_app::{App, AppExit, Plugin, PostUpdate};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use dioxus_core::ElementId;
use vmux_ecs::{JobWake, KeyboardOwner, UiStateFlushSet};
use vmux_flex::{ComputedNode, FlexViewport, LayoutSystems, Node};

use crate::driver::dom::{TuiDomNode, TuiDomTree};
use crate::driver::effects::EffectApplier;
use crate::driver::elements::NodeKind;
use crate::driver::grid::{CellGrid, measure_text};
use crate::driver::paint::{PaintContext, paint_subtree};
use crate::driver::terminal::TerminalDriver;
use crate::style::CellStyle;
use crate::surface::{TuiDomStore, TuiPage};
use crate::terminal_plugin::{TuiAnimationActive, TuiSession};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TuiRenderSet {
    Reconcile,
    ApplyEffects,
    Paint,
    Flush,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TuiNode {
    pub page: Entity,
    pub element: ElementId,
}

#[derive(Resource, Default)]
struct TuiNodeIndex {
    entities: HashMap<(Entity, ElementId), Entity>,
    tick: u64,
}

pub struct TuiRenderPlugin;

impl Plugin for TuiRenderPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<TuiNodeIndex>()
            .configure_sets(
                PostUpdate,
                TuiRenderSet::Reconcile
                    .after(UiStateFlushSet)
                    .before(LayoutSystems::Viewport),
            )
            .configure_sets(
                PostUpdate,
                (
                    TuiRenderSet::ApplyEffects,
                    TuiRenderSet::Paint,
                    TuiRenderSet::Flush,
                )
                    .chain()
                    .after(LayoutSystems::PostLayout),
            )
            .add_systems(
                PostUpdate,
                (reconcile, ApplyDeferred)
                    .chain()
                    .in_set(TuiRenderSet::Reconcile),
            )
            .add_systems(PostUpdate, apply_effects.in_set(TuiRenderSet::ApplyEffects))
            .add_systems(PostUpdate, draw.in_set(TuiRenderSet::Paint))
            .add_systems(PostUpdate, flush.in_set(TuiRenderSet::Flush));
    }
}

fn reconcile(
    sessions: Query<Entity, With<TuiSession>>,
    pages: Query<Entity, With<TuiPage>>,
    mut store: NonSendMut<TuiDomStore>,
    mut index: ResMut<TuiNodeIndex>,
    mut animation: ResMut<TuiAnimationActive>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Some(session) = sessions.iter().next() else {
        return;
    };
    let waker = wake
        .as_deref()
        .map(|wake| wake.0.clone())
        .unwrap_or_else(|| Waker::noop().clone());
    let mut has_animation = false;
    let active_pages: Vec<Entity> = pages.iter().collect();
    index.entities.retain(|(page, _), entity| {
        if active_pages.contains(page) {
            true
        } else {
            commands.entity(*entity).despawn();
            false
        }
    });
    for page in active_pages {
        let Some(dom) = store.pages.get_mut(&page) else {
            continue;
        };
        let rendered = dom.render(&waker);
        has_animation |= dom.tree().has_animation();
        if !rendered && !dom.tree().is_dirty() {
            continue;
        }
        sync_dom_entities(
            page,
            session,
            dom.tree(),
            &mut index.entities,
            &mut commands,
        );
    }
    animation.0 = has_animation;
}

fn sync_dom_entities(
    page: Entity,
    session: Entity,
    tree: &TuiDomTree,
    entities: &mut HashMap<(Entity, ElementId), Entity>,
    commands: &mut Commands,
) {
    let valid_ids: HashSet<ElementId> = tree.all_nodes().keys().copied().collect();
    entities.retain(|(owner, element), entity| {
        if *owner != page || valid_ids.contains(element) {
            true
        } else {
            commands.entity(*entity).despawn();
            false
        }
    });
    sync_subtree(page, session, ElementId(0), None, tree, entities, commands);
}

fn sync_subtree(
    page: Entity,
    session: Entity,
    element: ElementId,
    parent_entity: Option<Entity>,
    tree: &TuiDomTree,
    entities: &mut HashMap<(Entity, ElementId), Entity>,
    commands: &mut Commands,
) {
    let Some(node) = tree.node(element) else {
        return;
    };
    let flex_node = flex_node_for(node);
    let entity = match entities.get(&(page, element)).copied() {
        Some(existing) => {
            commands.entity(existing).insert(flex_node);
            existing
        }
        None => {
            let mut spawned = commands.spawn((TuiNode { page, element }, flex_node));
            if parent_entity.is_none() {
                spawned.insert(FlexViewport(session));
            }
            let id = spawned.id();
            entities.insert((page, element), id);
            id
        }
    };
    if let Some(parent) = parent_entity {
        commands.entity(entity).insert(ChildOf(parent));
    }
    let children = node.children.clone();
    for child in children {
        sync_subtree(page, session, child, Some(entity), tree, entities, commands);
    }
}

fn flex_node_for(node: &TuiDomNode) -> Node {
    if node.placeholder {
        return Node {
            display: vmux_flex::Display::None,
            ..Node::default()
        };
    }
    let (intrinsic_w, intrinsic_h) = match &node.spec.kind {
        NodeKind::Text(text) => {
            let (width, height) = measure_text(text);
            (Some(width), Some(height))
        }
        NodeKind::TextInput {
            value, placeholder, ..
        } => {
            let sample = if value.is_empty() { placeholder } else { value };
            let (width, height) = measure_text(sample);
            (Some(width.max(8)), Some(height.max(1)))
        }
        NodeKind::Rule { vertical } => {
            if *vertical {
                (Some(1), None)
            } else {
                (None, Some(1))
            }
        }
        _ => (None, None),
    };
    node.spec.style.to_flex_node(intrinsic_w, intrinsic_h)
}

fn apply_effects(
    pages: Query<Entity, With<TuiPage>>,
    mut store: NonSendMut<TuiDomStore>,
    index: Res<TuiNodeIndex>,
    computed: Query<&'static ComputedNode>,
) {
    for page in &pages {
        let Some(dom) = store.pages.get_mut(&page) else {
            continue;
        };
        let applier = EffectApplier {
            page,
            entities: &index.entities,
            computed: &computed,
        };
        for effect in dom.drain_effects() {
            applier.apply(dom, effect);
        }
    }
}

fn draw(
    focused_pages: Query<Entity, (With<TuiPage>, With<KeyboardOwner>)>,
    all_pages: Query<Entity, With<TuiPage>>,
    mut grids: Query<&mut CellGrid, With<TuiSession>>,
    computed: Query<&'static ComputedNode>,
    mut index: ResMut<TuiNodeIndex>,
    mut store: NonSendMut<TuiDomStore>,
) {
    let Some(page) = focused_pages
        .iter()
        .next()
        .or_else(|| all_pages.iter().next())
    else {
        return;
    };
    let Some(mut grid) = grids.iter_mut().next() else {
        return;
    };
    let Some(dom) = store.pages.get_mut(&page) else {
        return;
    };
    let has_animation = dom.tree().has_animation();
    if !dom.tree().is_dirty() && !has_animation {
        return;
    }
    if has_animation {
        index.tick = index.tick.wrapping_add(1);
    }
    grid.begin_frame();
    let clip = grid.bounds();
    let context = PaintContext {
        page,
        entities: &index.entities,
        computed: &computed,
        focused: dom.focused(),
        tick: index.tick,
    };
    paint_subtree(
        &context,
        dom.tree(),
        ElementId(0),
        (0, 0),
        clip,
        CellStyle::default(),
        0,
        &mut grid,
    );
    dom.tree_mut().clear_dirty();
}

fn flush(
    driver: Option<NonSend<TerminalDriver>>,
    mut grids: Query<&mut CellGrid, With<TuiSession>>,
    mut exits: MessageWriter<AppExit>,
) {
    let Some(driver) = driver else {
        return;
    };
    let Some(mut grid) = grids.iter_mut().next() else {
        return;
    };
    if driver.flush_grid(&mut grid).is_err() {
        exits.write(AppExit::error());
    }
}

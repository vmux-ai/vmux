use std::collections::{HashMap, HashSet};
use std::task::Waker;

use bevy_app::{App, AppExit, Plugin, PostUpdate};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use dioxus_core::ElementId;
use vmux_ecs::{JobWake, KeyboardOwner, UiStateFlushSet};
use vmux_flex::{FlexViewport, LayoutSystems, Node};

use crate::driver::dom::{TuiDomMut, TuiDomNode, TuiDomTree};
use crate::driver::terminal::TerminalDriver;
use crate::elements::NodeKind;
use crate::encoder::FrameDiffEncoder;
use crate::grid::{CellGrid, TextCells, TuiHitMap};
use crate::surface::{TuiDomStore, TuiPage};
use crate::terminal_plugin::{TuiAnimationActive, TuiSession};

mod effects;
mod paint;

#[vmux_ecs::system_set]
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
    last_painted_page: Option<Entity>,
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

#[derive(bevy_ecs::system::SystemParam)]
struct DomEntitySync<'w, 's> {
    index: ResMut<'w, TuiNodeIndex>,
    commands: Commands<'w, 's>,
}

impl DomEntitySync<'_, '_> {
    fn sync_dom_entities(&mut self, page: Entity, session: Entity, tree: &TuiDomTree) {
        let valid_ids: HashSet<ElementId> = tree.all_nodes().keys().copied().collect();
        self.sync_subtree(page, session, ElementId(0), None, tree);
        self.index.entities.retain(|(owner, element), entity| {
            if *owner != page || valid_ids.contains(element) {
                true
            } else {
                self.commands.entity(*entity).try_despawn();
                false
            }
        });
    }

    fn sync_subtree(
        &mut self,
        page: Entity,
        session: Entity,
        element: ElementId,
        parent_entity: Option<Entity>,
        tree: &TuiDomTree,
    ) -> Option<Entity> {
        let node = tree.node(element)?;
        let flex_node = FlexNodeSpec(node).build();
        let entity = match self.index.entities.get(&(page, element)).copied() {
            Some(existing) => {
                self.commands.entity(existing).insert(flex_node);
                existing
            }
            None => {
                let mut spawned = self.commands.spawn((TuiNode { page, element }, flex_node));
                if parent_entity.is_none() {
                    spawned.insert(FlexViewport(session));
                }
                let id = spawned.id();
                self.index.entities.insert((page, element), id);
                id
            }
        };
        if let Some(parent) = parent_entity {
            self.commands.entity(entity).insert(ChildOf(parent));
        }
        let children = node.children.clone();
        let mut child_entities = Vec::with_capacity(children.len());
        for child in children {
            if let Some(child_entity) = self.sync_subtree(page, session, child, Some(entity), tree)
            {
                child_entities.push(child_entity);
            }
        }
        if !child_entities.is_empty() {
            self.commands
                .entity(entity)
                .replace_related::<ChildOf>(&child_entities);
        }
        Some(entity)
    }
}

#[derive(Clone, Copy)]
struct FlexNodeSpec<'a>(&'a TuiDomNode);

impl FlexNodeSpec<'_> {
    fn build(self) -> Node {
        let node = self.0;
        if node.placeholder {
            return Node {
                display: vmux_flex::Display::None,
                ..Node::default()
            };
        }
        let (intrinsic_w, intrinsic_h) = match &node.spec.kind {
            NodeKind::Text(text) => {
                let (width, height) = TextCells(text).measure();
                (Some(width), Some(height))
            }
            NodeKind::TextInput {
                value, placeholder, ..
            } => {
                let sample = if value.is_empty() { placeholder } else { value };
                let (width, height) = TextCells(sample).measure();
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
        crate::style::TuiStyleLayout(&node.spec.style).to_flex_node(intrinsic_w, intrinsic_h)
    }
}

fn reconcile(
    sessions: Query<Entity, With<TuiSession>>,
    pages: Query<Entity, With<TuiPage>>,
    mut store: NonSendMut<TuiDomStore>,
    mut sync: DomEntitySync,
    mut animation: ResMut<TuiAnimationActive>,
    wake: Option<Res<JobWake>>,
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
    sync.index.entities.retain(|(page, _), entity| {
        if active_pages.contains(page) {
            true
        } else {
            sync.commands.entity(*entity).try_despawn();
            false
        }
    });
    for page in active_pages {
        let Some(dom) = store.pages.get_mut(&page) else {
            continue;
        };
        let rendered = TuiDomMut(dom).render(&waker);
        if dom.host().has_outbound() {
            waker.wake_by_ref();
        }
        has_animation |= dom.tree().has_animation();
        if !rendered && !dom.tree().is_dirty() {
            continue;
        }
        sync.sync_dom_entities(page, session, dom.tree());
    }
    animation.0 = has_animation;
}

fn apply_effects(
    pages: Query<Entity, With<TuiPage>>,
    mut store: NonSendMut<TuiDomStore>,
    targets: effects::TuiEffectTargets,
) {
    for page in &pages {
        let Some(dom) = store.pages.get_mut(&page) else {
            continue;
        };
        for effect in dom.drain_effects() {
            targets.apply(page, dom, effect);
        }
    }
}

fn draw(
    focused_pages: Query<Entity, (With<TuiPage>, With<KeyboardOwner>)>,
    all_pages: Query<Entity, With<TuiPage>>,
    mut sessions: Query<(&mut CellGrid, &mut TuiHitMap), With<TuiSession>>,
    mut painter: paint::TuiPainter,
    mut store: NonSendMut<TuiDomStore>,
) {
    let Some(page) = focused_pages
        .iter()
        .next()
        .or_else(|| all_pages.iter().next())
    else {
        return;
    };
    let Some((mut grid, mut hits)) = sessions.iter_mut().next() else {
        return;
    };
    let Some(dom) = store.pages.get_mut(&page) else {
        return;
    };
    painter.draw_page(page, dom, &mut grid, &mut hits);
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
    let bytes = FrameDiffEncoder(driver.color_profile()).encode(&grid);
    if driver.write_frame(&bytes).is_err() {
        exits.write(AppExit::error());
        return;
    }
    crate::grid::CellGridMut(&mut grid).commit();
}

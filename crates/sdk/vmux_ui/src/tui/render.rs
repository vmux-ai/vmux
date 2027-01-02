use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use bevy_app::{App, Plugin, PostUpdate};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use dioxus_core::ElementId;
use unicode_segmentation::UnicodeSegmentation;
use vmux_ecs::{JobWake, KeyboardOwner, UiStateFlushSet};
use vmux_flex::{ComputedNode, Direction, LayoutSystems, Node, Val, Viewport};

use crate::tui::dom::{TuiDomNode, TuiDomTree};
use crate::tui::elements::NodeKind;
use crate::tui::grid::{Cell, CellGrid, CellRect, TextCells, TuiHitMap};
use crate::tui::style::{TextWrap, TuiStyleLayout};
use crate::tui::surface::{TuiDomStore, TuiPage, TuiSurfacePlugin};
use crate::tui::terminal::TerminalDriver;
use crate::tui::terminal_plugin::{TuiAnimationActive, TuiSession};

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
    last_cols: u16,
}

pub struct VirtualDomGridPlugin;

pub type TuiRenderPlugin = VirtualDomGridPlugin;

impl Plugin for VirtualDomGridPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<TuiNodeIndex>()
            .add_plugins(TuiSurfacePlugin)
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
            .add_systems(PostUpdate, apply.in_set(TuiRenderSet::ApplyEffects))
            .add_systems(PostUpdate, draw.in_set(TuiRenderSet::Paint));
    }
}

struct SyncedDomEntities;

impl
    From<(
        &mut TuiNodeIndex,
        &mut Commands<'_, '_>,
        Entity,
        Entity,
        &TuiDomTree,
        u16,
    )> for SyncedDomEntities
{
    fn from(
        (index, commands, page, session, tree, viewport_cols): (
            &mut TuiNodeIndex,
            &mut Commands<'_, '_>,
            Entity,
            Entity,
            &TuiDomTree,
            u16,
        ),
    ) -> Self {
        let valid_ids: HashSet<ElementId> = tree.nodes.keys().copied().collect();
        let mut stack = vec![(ElementId(0), None, viewport_cols)];
        while let Some((element, parent_entity, available_width)) = stack.pop() {
            let Some(node) = tree.nodes.get(&element) else {
                continue;
            };
            let FlexNodeSpec {
                inner_width,
                node: flex_node,
            } = FlexNodeSpec::from((node, available_width));
            let entity = match index.entities.get(&(page, element)).copied() {
                Some(existing) => {
                    commands.entity(existing).insert(flex_node);
                    existing
                }
                None => {
                    let mut spawned = commands.spawn((TuiNode { page, element }, flex_node));
                    if parent_entity.is_none() {
                        spawned.insert(Viewport(session));
                    }
                    let id = spawned.id();
                    index.entities.insert((page, element), id);
                    id
                }
            };
            if let Some(parent) = parent_entity {
                commands.entity(entity).insert(ChildOf(parent));
            }
            let child_widths = WidthBudget::from((node, tree, inner_width)).0;
            let mut child_entities = Vec::with_capacity(node.children.len());
            let mut next = Vec::with_capacity(node.children.len());
            for (&child, child_width) in node.children.iter().zip(child_widths) {
                if !tree.nodes.contains_key(&child) {
                    continue;
                }
                let child_entity = match index.entities.get(&(page, child)).copied() {
                    Some(existing) => existing,
                    None => {
                        let id = commands
                            .spawn(TuiNode {
                                page,
                                element: child,
                            })
                            .id();
                        index.entities.insert((page, child), id);
                        id
                    }
                };
                child_entities.push(child_entity);
                next.push((child, Some(entity), child_width));
            }
            if !child_entities.is_empty() {
                commands
                    .entity(entity)
                    .replace_related::<ChildOf>(&child_entities);
            }
            for item in next.into_iter().rev() {
                stack.push(item);
            }
        }
        index.entities.retain(|(owner, element), entity| {
            if *owner != page || valid_ids.contains(element) {
                true
            } else {
                commands.entity(*entity).try_despawn();
                false
            }
        });
        Self
    }
}

struct WidthBudget(Vec<u16>);

impl From<(&TuiDomNode, &TuiDomTree, u16)> for WidthBudget {
    fn from((node, tree, inner_width): (&TuiDomNode, &TuiDomTree, u16)) -> Self {
        let style = &node.spec.style;
        let children = &node.children;
        if style.direction != Direction::Row {
            return Self(vec![inner_width; children.len()]);
        }
        let mut fixed_total = 0u16;
        let mut flex_count = 0usize;
        let mut visible_count = 0usize;
        let mut fixed_each = Vec::with_capacity(children.len());
        for &child_id in children {
            let child = tree.nodes.get(&child_id);
            if child
                .is_some_and(|n| !n.placeholder && n.spec.style.display != vmux_flex::Display::None)
            {
                visible_count += 1;
            }
            let fixed = child.and_then(|child_node| {
                let child_style = &child_node.spec.style;
                if child_node.placeholder || child_style.display == vmux_flex::Display::None {
                    return Some(0);
                }
                if child_style.flex_grow > 0.0 {
                    return None;
                }
                let inset = u16::from(child_style.border).saturating_mul(2);
                match child_style.width {
                    Val::Px(px) if px.is_finite() => Some(px.max(0.0).round() as u16),
                    Val::Percent(pct) if pct.is_finite() => Some(
                        (f32::from(inner_width) * pct.clamp(0.0, 100.0) / 100.0).round() as u16,
                    ),
                    Val::Auto => match &child_node.spec.kind {
                        NodeKind::Text(text) if child_style.wrap != TextWrap::Wrap => {
                            Some(<(u16, u16)>::from(TextCells(text)).0.saturating_add(inset))
                        }
                        NodeKind::Rule { vertical: true } => Some(1u16.saturating_add(inset)),
                        _ => None,
                    },
                    _ => None,
                }
            });
            if let Some(w) = fixed {
                fixed_total = fixed_total.saturating_add(w);
            } else {
                flex_count += 1;
            }
            fixed_each.push(fixed);
        }
        let gap_count = u16::try_from(visible_count.saturating_sub(1)).unwrap_or(u16::MAX);
        let gaps = style.column_gap.saturating_mul(gap_count);
        let remaining = inner_width.saturating_sub(fixed_total.saturating_add(gaps));
        let flex_share = if flex_count > 0 {
            (remaining / u16::try_from(flex_count).unwrap_or(1)).max(1)
        } else {
            inner_width
        };
        Self(
            fixed_each
                .into_iter()
                .map(|fixed| fixed.unwrap_or(flex_share).max(1))
                .collect(),
        )
    }
}

struct FlexNodeSpec {
    inner_width: u16,
    node: Node,
}

impl From<(&TuiDomNode, u16)> for FlexNodeSpec {
    fn from((node, available_width): (&TuiDomNode, u16)) -> Self {
        let style = &node.spec.style;
        let outer = match style.width {
            Val::Px(px) if px.is_finite() => px.max(0.0).round() as u16,
            Val::Percent(pct) if pct.is_finite() => {
                (f32::from(available_width) * pct.clamp(0.0, 100.0) / 100.0).round() as u16
            }
            _ => available_width,
        };
        let inset = u16::from(style.border).saturating_mul(2);
        let padding = style.padding.left.saturating_add(style.padding.right);
        let inner_width = outer.saturating_sub(inset.saturating_add(padding)).max(1);
        if node.placeholder {
            return Self {
                inner_width,
                node: Node {
                    display: vmux_flex::Display::None,
                    ..Node::default()
                },
            };
        }
        let (intrinsic_w, intrinsic_h) = match &node.spec.kind {
            NodeKind::Text(text) if style.wrap == TextWrap::Wrap => {
                let (w, c) = (inner_width.max(1), TextCells(text));
                let limit = usize::from(w);
                let mut rows = 0usize;
                for line in text.split('\n') {
                    rows += 1;
                    let mut col = 0usize;
                    for grapheme in line.graphemes(true) {
                        let width = usize::from(u8::from(TextCells(grapheme)));
                        if width == 0 {
                            continue;
                        }
                        if col + width > limit && col > 0 {
                            rows += 1;
                            col = 0;
                        }
                        col += width;
                    }
                }
                (
                    Some(<(u16, u16)>::from(c).0.min(w)),
                    Some(u16::try_from(rows.max(1)).unwrap_or(u16::MAX)),
                )
            }
            NodeKind::Text(text) => {
                let (width, height) = <(u16, u16)>::from(TextCells(text));
                (Some(width), Some(height))
            }
            NodeKind::TextInput {
                value, placeholder, ..
            } => {
                let sample = if value.is_empty() { placeholder } else { value };
                let (width, height) = <(u16, u16)>::from(TextCells(sample));
                (Some(width.max(8)), Some(height.max(1)))
            }
            NodeKind::Rule { vertical: true } => (Some(1), None),
            NodeKind::Rule { vertical: false } => (None, Some(1)),
            _ => (None, None),
        };
        Self {
            inner_width,
            node: Node::from(TuiStyleLayout {
                style,
                intrinsic_width: intrinsic_w,
                intrinsic_height: intrinsic_h,
            }),
        }
    }
}

fn reconcile(
    sessions: Query<(Entity, &CellGrid), With<TuiSession>>,
    mut store: NonSendMut<TuiDomStore>,
    pages: Query<Entity, With<TuiPage>>,
    mut index: ResMut<TuiNodeIndex>,
    mut commands: Commands,
    mut animations: Query<&mut TuiAnimationActive>,
    wake: Option<Res<JobWake>>,
) {
    let Some((session, grid)) = sessions.iter().next() else {
        return;
    };
    let viewport_cols = grid.cols.max(1);
    let cols_changed = index.last_cols != viewport_cols;
    index.last_cols = viewport_cols;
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
            commands.entity(*entity).try_despawn();
            false
        }
    });
    for page in active_pages {
        let Some(dom) = store.pages.get_mut(&page) else {
            continue;
        };
        let rendered = if !dom.rebuilt {
            let palette = dom.tree.palette;
            dom.tree = TuiDomTree::from(palette);
            dom.dom.rebuild(&mut dom.tree);
            dom.snapshots.0.borrow_mut().values.clear();
            dom.rebuilt = true;
            let mut context = Context::from_waker(&waker);
            if pin!(dom.dom.wait_for_work()).poll(&mut context).is_ready() {
                waker.wake_by_ref();
            }
            true
        } else {
            let mut context = Context::from_waker(&waker);
            let has_work = matches!(
                pin!(dom.dom.wait_for_work()).poll(&mut context),
                Poll::Ready(())
            );
            if !has_work {
                dom.tree.dirty
            } else {
                dom.dom.render_immediate(&mut dom.tree);
                let mut context = Context::from_waker(&waker);
                if pin!(dom.dom.wait_for_work()).poll(&mut context).is_ready() {
                    waker.wake_by_ref();
                }
                true
            }
        };
        if bool::from(dom.host.as_ref()) {
            waker.wake_by_ref();
        }
        has_animation |= dom
            .tree
            .nodes
            .values()
            .any(|node| matches!(node.spec.kind, NodeKind::MatrixRain { .. }));
        if !rendered && !dom.tree.dirty && !cols_changed {
            continue;
        }
        let _ = SyncedDomEntities::from((
            &mut *index,
            &mut commands,
            page,
            session,
            &dom.tree,
            viewport_cols,
        ));
    }
    if let Ok(mut animation) = animations.single_mut() {
        animation.0 = has_animation;
    }
}

fn apply(
    pages: Query<Entity, With<TuiPage>>,
    mut store: NonSendMut<TuiDomStore>,
    index: Res<TuiNodeIndex>,
    computed: Query<&ComputedNode>,
    driver: Option<NonSend<TerminalDriver>>,
) {
    let _ = effects::AppliedTuiEffects::from((
        &pages,
        &mut *store,
        &*index,
        &computed,
        driver.as_deref(),
    ));
}

fn draw(
    mut sessions: Query<(&mut CellGrid, &mut TuiHitMap), With<TuiSession>>,
    focused_pages: Query<Entity, (With<TuiPage>, With<KeyboardOwner>)>,
    all_pages: Query<Entity, With<TuiPage>>,
    computed: Query<&ComputedNode>,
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
    let Some((mut grid, mut hits)) = sessions.iter_mut().next() else {
        return;
    };
    let Some(dom) = store.pages.get_mut(&page) else {
        return;
    };
    let has_animation = dom
        .tree
        .nodes
        .values()
        .any(|node| matches!(node.spec.kind, NodeKind::MatrixRain { .. }));
    let page_changed = index.last_painted_page != Some(page);
    if !dom.tree.dirty && !has_animation && !page_changed && !grid.full_redraw {
        return;
    }
    index.last_painted_page = Some(page);
    if has_animation {
        index.tick = index.tick.wrapping_add(1);
    }
    grid.back.fill(Cell::default());
    grid.cursor = None;
    hits.regions.clear();
    let clip = CellRect::from(&*grid);
    let focused = Option::<ElementId>::from(&*dom);
    let tick = index.tick;
    let _ = paint::PaintedTuiTree::from((
        &*index,
        &computed,
        (page, focused, tick),
        &dom.tree,
        clip,
        (&mut *grid, &mut *hits),
    ));
    dom.tree.dirty = false;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::prelude::*;
    use dioxus::prelude::*;
    use vmux_ecs::KeyboardOwner;

    #[component]
    fn WrappedParagraphPage() -> Element {
        rsx! {
            View {
                direction: Direction::Column,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                Text {
                    text: "abcdefghij1234567890".to_string(),
                    wrap: TextWrap::Wrap,
                }
                Text {
                    text: "AFTER".to_string(),
                }
            }
        }
    }

    #[test]
    fn wrapped_text_reserves_multi_row_height_and_reflows_on_resize() {
        let mut app = App::new();
        app.add_plugins(TuiPlugin::headless(10, 6)).add_systems(
            bevy_app::Startup,
            |mut commands: Commands| {
                commands.spawn((
                    (
                        TuiPage::default(),
                        TuiPageMount(WrappedParagraphPage as fn() -> _),
                    ),
                    KeyboardOwner,
                    Name::new("page"),
                ));
            },
        );

        app.update();
        app.update();

        let grid = app
            .world_mut()
            .query_filtered::<&CellGrid, With<TuiSession>>()
            .single(app.world())
            .unwrap();
        let rows: Vec<String> = String::from(grid).lines().map(str::to_string).collect();
        assert_eq!(rows[0], "abcdefghij");
        assert_eq!(rows[1], "1234567890");
        assert_eq!(rows[2], "AFTER");

        app.world_mut()
            .write_message(TuiTerminalInput::Resize { cols: 20, rows: 6 });
        app.update();

        let grid = app
            .world_mut()
            .query_filtered::<&CellGrid, With<TuiSession>>()
            .single(app.world())
            .unwrap();
        let rows: Vec<String> = String::from(grid).lines().map(str::to_string).collect();
        assert_eq!(rows[0], "abcdefghij1234567890");
        assert_eq!(rows[1], "AFTER");
    }
}

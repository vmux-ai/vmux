use std::collections::{HashMap, HashSet};
use std::io::{self, Write};
use std::task::Waker;

use bevy_app::{App, AppExit, Plugin, PostUpdate};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use dioxus_core::ElementId;
use vmux_ecs::{JobWake, KeyboardOwner, UiStateFlushSet};
use vmux_flex::{FlexDirection, FlexViewport, LayoutSystems, Node, Val};

use crate::dom::{TuiDomMut, TuiDomNode, TuiDomTree};
use crate::elements::NodeKind;
use crate::encoder::FrameDiffEncoder;
use crate::grid::{Cell, CellGrid, CellRect, TextCells, TuiHitMap};
use crate::style::{CellStyle, TextWrap};
use crate::surface::{TuiDomStore, TuiPage};
use crate::terminal::TerminalDriver;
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
    last_cols: u16,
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
    fn sync_dom_entities(
        &mut self,
        page: Entity,
        session: Entity,
        tree: &TuiDomTree,
        viewport_cols: u16,
    ) {
        let valid_ids: HashSet<ElementId> = tree.all_nodes().keys().copied().collect();
        self.sync_subtree(page, session, ElementId(0), None, tree, viewport_cols);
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
        available_width: u16,
    ) -> Option<Entity> {
        let node = tree.node(element)?;
        let spec = FlexNodeSpec(node);
        let inner_width = spec.inner_width(available_width);
        let flex_node = spec.build(inner_width);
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
        let child_widths = WidthBudget(node).child_widths(tree, inner_width);
        let mut child_entities = Vec::with_capacity(children.len());
        for (child, child_width) in children.into_iter().zip(child_widths) {
            if let Some(child_entity) =
                self.sync_subtree(page, session, child, Some(entity), tree, child_width)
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
struct WidthBudget<'a>(&'a TuiDomNode);

impl WidthBudget<'_> {
    fn fixed_row_width(self, available_width: u16) -> Option<u16> {
        let style = &self.0.spec.style;
        if self.0.placeholder || style.display == vmux_flex::Display::None {
            return Some(0);
        }
        if style.flex_grow > 0.0 {
            return None;
        }
        let inset = style.border.inset().saturating_mul(2);
        match style.width {
            Val::Px(px) if px.is_finite() => Some(px.max(0.0).round() as u16),
            Val::Percent(pct) if pct.is_finite() => {
                Some((f32::from(available_width) * pct.clamp(0.0, 100.0) / 100.0).round() as u16)
            }
            Val::Auto => match &self.0.spec.kind {
                NodeKind::Text(text) if style.wrap != TextWrap::Wrap => {
                    Some(TextCells(text).measure().0.saturating_add(inset))
                }
                NodeKind::Rule { vertical: true } => Some(1u16.saturating_add(inset)),
                _ => None,
            },
            _ => None,
        }
    }

    fn child_widths(self, tree: &TuiDomTree, inner_width: u16) -> Vec<u16> {
        let children = &self.0.children;
        if self.0.spec.style.direction != FlexDirection::Row {
            return vec![inner_width; children.len()];
        }
        let mut fixed_total = 0u16;
        let mut flex_count = 0usize;
        let mut visible_count = 0usize;
        let mut fixed_each = Vec::with_capacity(children.len());
        for &child_id in children {
            let child = tree.node(child_id);
            if child
                .is_some_and(|n| !n.placeholder && n.spec.style.display != vmux_flex::Display::None)
            {
                visible_count += 1;
            }
            let fixed = child.and_then(|c| WidthBudget(c).fixed_row_width(inner_width));
            if let Some(w) = fixed {
                fixed_total = fixed_total.saturating_add(w);
            } else {
                flex_count += 1;
            }
            fixed_each.push(fixed);
        }
        let gaps = self
            .0
            .spec
            .style
            .column_gap
            .saturating_mul(u16::try_from(visible_count.saturating_sub(1)).unwrap_or(u16::MAX));
        let remaining = inner_width.saturating_sub(fixed_total.saturating_add(gaps));
        let flex_share = if flex_count > 0 {
            (remaining / u16::try_from(flex_count).unwrap_or(1)).max(1)
        } else {
            inner_width
        };
        fixed_each
            .into_iter()
            .map(|fixed| fixed.unwrap_or(flex_share).max(1))
            .collect()
    }
}

#[derive(Clone, Copy)]
struct FlexNodeSpec<'a>(&'a TuiDomNode);

impl FlexNodeSpec<'_> {
    fn inner_width(self, available_width: u16) -> u16 {
        let style = &self.0.spec.style;
        let outer = match style.width {
            Val::Px(px) if px.is_finite() => px.max(0.0).round() as u16,
            Val::Percent(pct) if pct.is_finite() => {
                (f32::from(available_width) * pct.clamp(0.0, 100.0) / 100.0).round() as u16
            }
            _ => available_width,
        };
        let inset = style.border.inset().saturating_mul(2);
        let padding = style.padding.left.saturating_add(style.padding.right);
        outer.saturating_sub(inset.saturating_add(padding)).max(1)
    }

    fn build(self, inner_width: u16) -> Node {
        let node = self.0;
        if node.placeholder {
            return Node {
                display: vmux_flex::Display::None,
                ..Node::default()
            };
        }
        let (intrinsic_w, intrinsic_h) = match &node.spec.kind {
            NodeKind::Text(text) if node.spec.style.wrap == TextWrap::Wrap => {
                let (width, _) = TextCells(text).measure();
                let wrap_width = inner_width.max(1);
                let height = TextCells(text).measure_wrapped(wrap_width);
                (Some(width.min(wrap_width)), Some(height))
            }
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
            NodeKind::Rule { vertical: true } => (Some(1), None),
            NodeKind::Rule { vertical: false } => (None, Some(1)),
            _ => (None, None),
        };
        Node::from(crate::style::TuiStyleLayout {
            style: &node.spec.style,
            intrinsic_width: intrinsic_w,
            intrinsic_height: intrinsic_h,
        })
    }
}

fn reconcile(
    sessions: Query<(Entity, &CellGrid), With<TuiSession>>,
    pages: Query<Entity, With<TuiPage>>,
    mut store: NonSendMut<TuiDomStore>,
    mut sync: DomEntitySync,
    mut animation: ResMut<TuiAnimationActive>,
    wake: Option<Res<JobWake>>,
) {
    let Some((session, grid)) = sessions.iter().next() else {
        return;
    };
    let viewport_cols = grid.cols.max(1);
    let cols_changed = sync.index.last_cols != viewport_cols;
    sync.index.last_cols = viewport_cols;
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
        if !rendered && !dom.tree().is_dirty() && !cols_changed {
            continue;
        }
        sync.sync_dom_entities(page, session, dom.tree(), viewport_cols);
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
    let has_animation = dom.tree().has_animation();
    let page_changed = painter.index.last_painted_page != Some(page);
    if !dom.tree().is_dirty() && !has_animation && !page_changed && !grid.full_redraw {
        return;
    }
    painter.index.last_painted_page = Some(page);
    if has_animation {
        painter.index.tick = painter.index.tick.wrapping_add(1);
    }
    grid.back.fill(Cell::default());
    grid.cursor = None;
    hits.regions.clear();
    let clip = CellRect::from(&*grid);
    let focused = dom.focused();
    let tick = painter.index.tick;
    painter.paint_subtree(
        page,
        focused,
        tick,
        dom.tree(),
        ElementId(0),
        (0, 0),
        clip,
        CellStyle::default(),
        0,
        &mut grid,
        &mut hits,
    );
    TuiDomMut(dom).tree_mut().clear_dirty();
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
    let bytes = Vec::<u8>::from(FrameDiffEncoder {
        profile: driver.options.color_profile,
        grid: &grid,
    });
    if !bytes.is_empty() {
        let mut stdout = io::stdout().lock();
        if stdout
            .write_all(&bytes)
            .and_then(|()| stdout.flush())
            .is_err()
        {
            exits.write(AppExit::error());
            return;
        }
    }
    let grid = &mut *grid;
    grid.front.clone_from(&grid.back);
    grid.committed_cursor = grid.cursor;
    grid.full_redraw = false;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GridLayout;
    use crate::prelude::*;
    use dioxus::prelude::*;

    #[component]
    fn WrappedParagraphPage() -> Element {
        rsx! {
            View {
                direction: FlexDirection::Column,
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
                    TuiPage::new(WrappedParagraphPage),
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
        let rows: Vec<String> = GridLayout::for_grid(grid)
            .plain_text(grid)
            .lines()
            .map(str::to_string)
            .collect();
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
        let rows: Vec<String> = GridLayout::for_grid(grid)
            .plain_text(grid)
            .lines()
            .map(str::to_string)
            .collect();
        assert_eq!(rows[0], "abcdefghij1234567890");
        assert_eq!(rows[1], "AFTER");
    }
}

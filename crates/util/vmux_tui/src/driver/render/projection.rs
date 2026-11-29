use bevy::prelude::{Entity, RelationshipTarget};
use vmux_ecs::UiState;
use vmux_layout::pane::PaneSplitDirection;
use vmux_terminal::TerminalPlugin;

use crate::world::{Divider, LayoutProjection, PaneView, Rect, SplitAxis};

impl LayoutProjection<'_, '_> {
    pub(crate) fn pane_views(
        &self,
        workspace: Rect,
        pane_gap: bool,
    ) -> (Vec<PaneView>, Vec<Divider>, Option<Entity>) {
        let Some(tab) = self.active_tab() else {
            return (Vec::new(), Vec::new(), None);
        };
        let focused = self.focused_pane_in(tab);
        if let Ok(zoomed) = self.zoomed.get(tab) {
            let view = self.build_pane_view(zoomed.leaf, workspace, true);
            return (vec![view], Vec::new(), Some(zoomed.leaf));
        }
        let Some(root) = self.root_pane_of(tab) else {
            return (Vec::new(), Vec::new(), focused);
        };
        let mut rects = Vec::new();
        let mut dividers = Vec::new();
        self.layout_pane_subtree(root, workspace, pane_gap, &mut rects, &mut dividers);
        let views = rects
            .into_iter()
            .map(|(pane, rect)| self.build_pane_view(pane, rect, Some(pane) == focused))
            .collect();
        (views, dividers, focused)
    }

    fn build_pane_view(&self, pane: Entity, rect: Rect, focused: bool) -> PaneView {
        let stack = self.active_stack_of(pane);
        let terminal = stack.and_then(|s| self.terminal_of(s));
        let viewport = terminal.and_then(|t| {
            self.terminals
                .get(t)
                .ok()
                .and_then(|(_, ui, _, _, _)| ui)
                .and_then(UiState::current)
                .map(|ui| ui.viewport.clone())
        });
        let title = self.terminal_title(terminal, stack);
        let url = self.terminal_url(terminal, stack);
        let scroll_top = terminal.and_then(|t| self.terminal_scroll_top(t));
        PaneView {
            pane,
            terminal,
            title,
            url,
            rect,
            focused,
            viewport,
            scroll_top,
        }
    }

    fn terminal_url(&self, terminal: Option<Entity>, stack: Option<Entity>) -> String {
        if let Some(entity) = terminal
            && let Ok((_, _, _, Some(meta), _)) = self.terminals.get(entity)
            && !meta.url.is_empty()
        {
            return meta.url.clone();
        }
        if let Some(entity) = stack
            && let Ok(meta) = self.metadata.get(entity)
            && !meta.url.is_empty()
        {
            return meta.url.clone();
        }
        TerminalPlugin::url().to_string()
    }

    fn terminal_title(&self, terminal: Option<Entity>, stack: Option<Entity>) -> String {
        if let Some(entity) = terminal
            && let Ok((_, ui, id, meta, _)) = self.terminals.get(entity)
        {
            if let Some(title) = id.and_then(|id| id.title.as_deref())
                && !title.is_empty()
            {
                return title.to_owned();
            }
            if let Some(ui) = ui.and_then(UiState::current)
                && !ui.title.is_empty()
            {
                return ui.title.clone();
            }
            if let Some(meta) = meta
                && !meta.title.is_empty()
            {
                return meta.title.clone();
            }
        }
        if let Some(entity) = stack
            && let Ok(meta) = self.metadata.get(entity)
            && !meta.title.is_empty()
        {
            return meta.title.clone();
        }
        "shell".into()
    }

    fn root_pane_of(&self, tab: Entity) -> Option<Entity> {
        self.children
            .get(tab)
            .ok()?
            .iter()
            .find(|&child| self.panes.contains(child))
    }

    pub(crate) fn focused_pane_in(&self, tab: Entity) -> Option<Entity> {
        let root = self.root_pane_of(tab)?;
        let mut leaves = Vec::new();
        self.collect_leaves(root, &mut leaves);
        leaves.into_iter().max_by_key(|&leaf| {
            self.panes
                .get(leaf)
                .ok()
                .and_then(|(_, _, ts)| ts.map(|t| t.0))
                .unwrap_or(0)
        })
    }

    fn collect_leaves(&self, pane: Entity, out: &mut Vec<Entity>) {
        if self.panes.get(pane).ok().and_then(|(s, _, _)| s).is_none() {
            out.push(pane);
            return;
        }
        if let Ok(children) = self.children.get(pane) {
            for child in children.iter() {
                if self.panes.contains(child) {
                    self.collect_leaves(child, out);
                }
            }
        }
    }

    pub(crate) fn terminal_of(&self, stack: Entity) -> Option<Entity> {
        self.children
            .get(stack)
            .ok()?
            .iter()
            .find(|&child| self.terminals.contains(child))
    }

    pub(crate) fn split_weights(
        &self,
        split: Entity,
        previous: Entity,
        next: Entity,
        axis: SplitAxis,
    ) -> Option<(f32, f32, f32)> {
        let (pane_split, _, _) = self.panes.get(split).ok()?;
        let expected = match pane_split?.direction {
            PaneSplitDirection::Row => SplitAxis::Vertical,
            PaneSplitDirection::Column => SplitAxis::Horizontal,
        };
        if expected != axis {
            return None;
        }
        let children: Vec<Entity> = self
            .children
            .get(split)
            .ok()?
            .iter()
            .filter(|&child| self.panes.contains(child))
            .collect();
        let adjacent = children
            .windows(2)
            .any(|pair| pair[0] == previous && pair[1] == next);
        if !adjacent {
            return None;
        }
        let mut total = 0.0f32;
        let mut prev_grow = 1.0f32;
        let mut next_grow = 1.0f32;
        for &child in &children {
            let weight = self
                .panes
                .get(child)
                .ok()
                .and_then(|(_, node, _)| node.map(|n| n.flex_grow.max(0.05)))
                .unwrap_or(1.0);
            if child == previous {
                prev_grow = weight;
            } else if child == next {
                next_grow = weight;
            }
            total += weight;
        }
        Some((prev_grow, next_grow, total.max(0.05)))
    }

    fn layout_pane_subtree(
        &self,
        pane: Entity,
        area: Rect,
        pane_gap: bool,
        rects: &mut Vec<(Entity, Rect)>,
        dividers: &mut Vec<Divider>,
    ) {
        let Some(split) = self.panes.get(pane).ok().and_then(|(split, _, _)| split) else {
            rects.push((pane, area));
            return;
        };
        let children: Vec<Entity> = self
            .children
            .get(pane)
            .map(|list| list.iter().filter(|&c| self.panes.contains(c)).collect())
            .unwrap_or_default();
        if children.is_empty() {
            rects.push((pane, area));
            return;
        }
        let axis = match split.direction {
            PaneSplitDirection::Row => SplitAxis::Vertical,
            PaneSplitDirection::Column => SplitAxis::Horizontal,
        };
        self.layout_split_children(pane, &children, axis, area, pane_gap, rects, dividers);
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_split_children(
        &self,
        split: Entity,
        children: &[Entity],
        axis: SplitAxis,
        area: Rect,
        pane_gap: bool,
        rects: &mut Vec<(Entity, Rect)>,
        dividers: &mut Vec<Divider>,
    ) {
        let weights: Vec<f32> = children
            .iter()
            .map(|&child| {
                self.panes
                    .get(child)
                    .ok()
                    .and_then(|(_, node, _)| node.map(|n| n.flex_grow.max(0.05)))
                    .unwrap_or(1.0)
            })
            .collect();
        let total_weight: f32 = weights.iter().sum::<f32>().max(0.05);
        let sep = u16::from(!pane_gap);
        let sep_count = children.len().saturating_sub(1) as u16;
        let total_span = match axis {
            SplitAxis::Vertical => area.w,
            SplitAxis::Horizontal => area.h,
        };
        let min_span: u16 = match axis {
            SplitAxis::Vertical => 2,
            SplitAxis::Horizontal => 1,
        };
        let avail = total_span.saturating_sub(sep * sep_count);
        let mut remaining = avail;
        let mut spans = Vec::with_capacity(children.len());
        for (index, &weight) in weights.iter().enumerate() {
            let is_last = index + 1 == children.len();
            let rest = (children.len() - index - 1) as u16;
            let proportional = (f32::from(avail) * (weight / total_weight)).round() as u16;
            let span = if is_last {
                remaining.max(1)
            } else if remaining >= min_span.saturating_mul(rest.saturating_add(1)) {
                let max_span = remaining.saturating_sub(min_span.saturating_mul(rest));
                proportional.clamp(min_span, max_span)
            } else {
                let max_span = remaining.saturating_sub(rest).max(1);
                proportional.clamp(1, max_span)
            };
            spans.push(span);
            remaining = remaining.saturating_sub(span);
        }
        let mut cursor = match axis {
            SplitAxis::Vertical => area.x,
            SplitAxis::Horizontal => area.y,
        };
        for (index, (&child, &span)) in children.iter().zip(&spans).enumerate() {
            let child_rect = match axis {
                SplitAxis::Vertical => Rect {
                    x: cursor,
                    y: area.y,
                    w: span,
                    h: area.h,
                },
                SplitAxis::Horizontal => Rect {
                    x: area.x,
                    y: cursor,
                    w: area.w,
                    h: span,
                },
            };
            self.layout_pane_subtree(child, child_rect, pane_gap, rects, dividers);
            cursor = cursor.saturating_add(span);
            if let Some(&next) = children.get(index + 1) {
                let pair_span = span.saturating_add(spans[index + 1]);
                let (x, y, len) = match axis {
                    SplitAxis::Vertical => (cursor, area.y, area.h),
                    SplitAxis::Horizontal => (area.x, cursor, area.w),
                };
                dividers.push(Divider {
                    split,
                    previous: child,
                    next,
                    axis,
                    x,
                    y,
                    len,
                    avail_span: avail,
                    pair_span,
                    visible: sep > 0,
                });
                cursor = cursor.saturating_add(sep);
            }
        }
    }
}

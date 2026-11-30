use std::collections::HashMap;

use bevy_ecs::prelude::{Entity, Query};
use dioxus_core::ElementId;
use unicode_width::UnicodeWidthStr;
use vmux_flex::ComputedNode;

use crate::driver::dom::{TuiDomNode, TuiDomTree};
use crate::driver::elements::NodeKind;
use crate::driver::grid::{CellGrid, CellRect, HitRegion};
use crate::style::{CellModifiers, CellStyle, Color, Overflow, TextWrap};

pub(crate) struct PaintContext<'a, 'w, 's> {
    pub(crate) page: Entity,
    pub(crate) entities: &'a HashMap<(Entity, ElementId), Entity>,
    pub(crate) computed: &'a Query<'w, 's, &'static ComputedNode>,
    pub(crate) focused: Option<ElementId>,
    pub(crate) tick: u64,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_subtree(
    ctx: &PaintContext<'_, '_, '_>,
    tree: &TuiDomTree,
    element: ElementId,
    scroll_offset: (i32, i32),
    clip: CellRect,
    inherited: CellStyle,
    base_z: i32,
    grid: &mut CellGrid,
) {
    let Some(node) = tree.node(element) else {
        return;
    };
    if node.placeholder || node.spec.style.display == vmux_flex::Display::None {
        return;
    }
    let Some(entity) = ctx.entities.get(&(ctx.page, element)).copied() else {
        return;
    };
    let Ok(layout) = ctx.computed.get(entity) else {
        return;
    };
    let raw = CellRect::from_computed(layout);
    let rect = CellRect {
        x: (i32::from(raw.x) - scroll_offset.0).max(0) as u16,
        y: (i32::from(raw.y) - scroll_offset.1).max(0) as u16,
        width: raw.width,
        height: raw.height,
    };
    let z_index = base_z.saturating_add(node.spec.style.z_index);
    let style = node.spec.style.cell.merge(inherited);

    if matches!(node.spec.kind, NodeKind::Modal { backdrop: true }) {
        dim_backdrop(grid);
    }

    let visible = rect.intersect(clip);
    if !visible.is_empty() {
        if style.bg != Color::Reset || matches!(node.spec.kind, NodeKind::Modal { .. }) {
            grid.fill_rect(rect, clip, style);
        }
        grid.draw_border(
            rect,
            clip,
            node.spec.style.border,
            node.spec.style.border_color,
            style.bg,
        );
        grid.record_hit(HitRegion {
            element,
            rect: visible,
            z_index,
            focusable: node.spec.focusable,
            scrollable: matches!(node.spec.kind, NodeKind::ScrollView { .. }),
        });
        paint_leaf_content(ctx, node, rect, clip, style, grid);
    }

    let child_clip = if matches!(node.spec.style.overflow, Overflow::Clip | Overflow::Scroll)
        || node.spec.style.border.inset() > 0
    {
        let inset = node.spec.style.border.inset();
        let inner = CellRect {
            x: rect.x.saturating_add(inset),
            y: rect.y.saturating_add(inset),
            width: rect.width.saturating_sub(inset * 2),
            height: rect.height.saturating_sub(inset * 2),
        };
        inner.intersect(clip)
    } else {
        clip
    };

    let next_scroll = match node.spec.kind {
        NodeKind::ScrollView {
            scroll_x, scroll_y, ..
        } => {
            let (sx, sy) = node.scroll_override.unwrap_or((scroll_x, scroll_y));
            (
                scroll_offset.0 + i32::from(sx),
                scroll_offset.1 + i32::from(sy),
            )
        }
        _ => scroll_offset,
    };

    let mut children = node.children.clone();
    children.sort_by_key(|child| {
        tree.node(*child)
            .map_or(0, |child_node| child_node.spec.style.z_index)
    });
    for child in children {
        paint_subtree(
            ctx,
            tree,
            child,
            next_scroll,
            child_clip,
            style,
            z_index,
            grid,
        );
    }
}

fn dim_backdrop(grid: &mut CellGrid) {
    let bounds = grid.bounds();
    for row in 0..bounds.height {
        for col in 0..bounds.width {
            if let Some(cell) = grid.cell(col, row).cloned() {
                let mut dimmed = cell.style;
                dimmed.modifiers.dim = true;
                grid.set_cell(col, row, &cell.symbol, cell.width, dimmed);
            }
        }
    }
}

fn paint_leaf_content(
    ctx: &PaintContext<'_, '_, '_>,
    node: &TuiDomNode,
    rect: CellRect,
    clip: CellRect,
    style: CellStyle,
    grid: &mut CellGrid,
) {
    let inset = node.spec.style.border.inset();
    let inner = CellRect {
        x: rect.x.saturating_add(inset),
        y: rect.y.saturating_add(inset),
        width: rect.width.saturating_sub(inset * 2),
        height: rect.height.saturating_sub(inset * 2),
    };
    match &node.spec.kind {
        NodeKind::Text(text) => {
            grid.draw_text(inner, clip, text, style, node.spec.style.wrap);
        }
        NodeKind::TextInput {
            value,
            placeholder,
            caret,
            focused,
            ..
        } => {
            let is_focused = *focused || ctx.focused == Some(node.id);
            let (display, text_style) = if value.is_empty() && !placeholder.is_empty() {
                let mut muted = style;
                muted.modifiers = CellModifiers {
                    dim: true,
                    ..muted.modifiers
                };
                (placeholder.as_str(), muted)
            } else {
                (value.as_str(), style)
            };
            grid.draw_text(inner, clip, display, text_style, TextWrap::Wrap);
            if is_focused && !inner.is_empty() {
                let byte = node.caret_override.unwrap_or(*caret).min(value.len());
                let prefix = value.get(..byte).unwrap_or(value.as_str());
                let line_idx = prefix.matches('\n').count() as u16;
                let last_line = prefix.rsplit('\n').next().unwrap_or("");
                let col_offset = UnicodeWidthStr::width(last_line) as u16;
                let cx = inner
                    .x
                    .saturating_add(col_offset)
                    .min(inner.right().saturating_sub(1));
                let cy = inner
                    .y
                    .saturating_add(line_idx)
                    .min(inner.bottom().saturating_sub(1));
                if clip.contains(cx, cy) {
                    grid.set_cursor(Some((cx, cy)));
                }
            }
        }
        NodeKind::Rule { vertical } => {
            let glyph = if *vertical { "│" } else { "─" };
            let visible = rect.intersect(clip);
            for row in visible.y..visible.bottom() {
                for col in visible.x..visible.right() {
                    grid.set_cell(col, row, glyph, 1, style);
                }
            }
        }
        NodeKind::MatrixRain { tick } => {
            paint_matrix_rain(inner, clip, style, tick.wrapping_add(ctx.tick), grid);
        }
        NodeKind::Box | NodeKind::ScrollView { .. } | NodeKind::Modal { .. } => {}
    }
}

fn paint_matrix_rain(
    rect: CellRect,
    clip: CellRect,
    style: CellStyle,
    tick: u64,
    grid: &mut CellGrid,
) {
    const GLYPHS: [&str; 8] = ["⠁", "⠃", "⠇", "⡇", "⣇", "⣧", "⣷", "⣿"];
    let area = rect.intersect(clip).intersect(grid.bounds());
    for row in area.y..area.bottom() {
        for col in area.x..area.right() {
            let phase = (u64::from(col) * 7 + u64::from(row) * 3 + tick) % 16;
            if phase < 8 {
                let mut cell_style = style;
                cell_style.modifiers.dim = phase > 3;
                grid.set_cell(col, row, GLYPHS[phase as usize], 1, cell_style);
            }
        }
    }
}

use bevy_ecs::prelude::{Entity, Query, ResMut};
use bevy_ecs::system::SystemParam;
use dioxus_core::ElementId;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;
use vmux_flex::ComputedNode;

use crate::driver::dom::{TuiDom, TuiDomNode, TuiDomTree};
use crate::elements::NodeKind;
use crate::grid::{CellGrid, CellRect, HitRegion, TuiHitMap, grapheme_cells};
use crate::style::{BorderStyle, CellModifiers, CellStyle, Color, Overflow, TextWrap};

use super::TuiNodeIndex;

#[derive(SystemParam)]
pub(super) struct TuiPainter<'w, 's> {
    computed: Query<'w, 's, &'static ComputedNode>,
    index: ResMut<'w, TuiNodeIndex>,
}

impl TuiPainter<'_, '_> {
    pub(super) fn draw_page(
        &mut self,
        page: Entity,
        dom: &mut TuiDom,
        grid: &mut CellGrid,
        hits: &mut TuiHitMap,
    ) {
        let has_animation = dom.tree().has_animation();
        if !dom.tree().is_dirty() && !has_animation {
            return;
        }
        if has_animation {
            self.index.tick = self.index.tick.wrapping_add(1);
        }
        grid.begin_frame();
        hits.clear();
        let clip = grid.bounds();
        let focused = dom.focused();
        let tick = self.index.tick;
        paint_subtree(
            self,
            page,
            focused,
            tick,
            dom.tree(),
            ElementId(0),
            (0, 0),
            clip,
            CellStyle::default(),
            0,
            grid,
            hits,
        );
        dom.tree_mut().clear_dirty();
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_subtree(
    painter: &TuiPainter<'_, '_>,
    page: Entity,
    focused: Option<ElementId>,
    tick: u64,
    tree: &TuiDomTree,
    element: ElementId,
    scroll_offset: (i32, i32),
    clip: CellRect,
    inherited: CellStyle,
    base_z: i32,
    grid: &mut CellGrid,
    hits: &mut TuiHitMap,
) {
    let Some(node) = tree.node(element) else {
        return;
    };
    if node.placeholder || node.spec.style.display == vmux_flex::Display::None {
        return;
    }
    let Some(entity) = painter.index.entities.get(&(page, element)).copied() else {
        return;
    };
    let Ok(layout) = painter.computed.get(entity) else {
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
            fill_rect(grid, rect, clip, style);
        }
        draw_border(
            grid,
            rect,
            clip,
            node.spec.style.border,
            node.spec.style.border_color,
            style.bg,
        );
        hits.record(HitRegion {
            element,
            rect: visible,
            z_index,
            focusable: node.spec.focusable,
            scrollable: matches!(node.spec.kind, NodeKind::ScrollView { .. }),
        });
        paint_leaf_content(focused, tick, node, rect, clip, style, grid);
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
            painter,
            page,
            focused,
            tick,
            tree,
            child,
            next_scroll,
            child_clip,
            style,
            z_index,
            grid,
            hits,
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

fn fill_rect(grid: &mut CellGrid, rect: CellRect, clip: CellRect, style: CellStyle) {
    let area = rect.intersect(clip).intersect(grid.bounds());
    for row in area.y..area.bottom() {
        for col in area.x..area.right() {
            grid.set_cell(col, row, " ", 1, style);
        }
    }
}

fn draw_border(
    grid: &mut CellGrid,
    rect: CellRect,
    clip: CellRect,
    border: BorderStyle,
    border_color: Color,
    bg: Color,
) {
    let Some((tl, tr, bl, br, h, v)) = border.glyphs() else {
        return;
    };
    if rect.width < 2 || rect.height < 2 {
        return;
    }
    let style = CellStyle {
        fg: border_color,
        bg,
        ..CellStyle::default()
    };
    let clip = clip.intersect(grid.bounds());
    let right = rect.right() - 1;
    let bottom = rect.bottom() - 1;
    for (col, row, glyph) in [
        (rect.x, rect.y, tl),
        (right, rect.y, tr),
        (rect.x, bottom, bl),
        (right, bottom, br),
    ] {
        if clip.contains(col, row) {
            grid.set_cell(col, row, glyph, 1, style);
        }
    }
    for col in (rect.x + 1)..right {
        if clip.contains(col, rect.y) {
            grid.set_cell(col, rect.y, h, 1, style);
        }
        if clip.contains(col, bottom) {
            grid.set_cell(col, bottom, h, 1, style);
        }
    }
    for row in (rect.y + 1)..bottom {
        if clip.contains(rect.x, row) {
            grid.set_cell(rect.x, row, v, 1, style);
        }
        if clip.contains(right, row) {
            grid.set_cell(right, row, v, 1, style);
        }
    }
}

fn draw_text(
    grid: &mut CellGrid,
    rect: CellRect,
    clip: CellRect,
    text: &str,
    style: CellStyle,
    wrap: TextWrap,
) {
    let visible = rect.intersect(clip).intersect(grid.bounds());
    if visible.is_empty() {
        return;
    }
    let mut row = rect.y;
    for line in text.split('\n') {
        if row >= rect.bottom() {
            break;
        }
        let mut col = rect.x;
        for grapheme in line.graphemes(true) {
            let width = grapheme_cells(grapheme);
            if width == 0 {
                continue;
            }
            if col.saturating_add(u16::from(width)) > rect.right() {
                match wrap {
                    TextWrap::Wrap => {
                        row = row.saturating_add(1);
                        if row >= rect.bottom() {
                            return;
                        }
                        col = rect.x;
                    }
                    TextWrap::Truncate => {
                        if rect.width > 0 && visible.contains(rect.right() - 1, row) {
                            grid.set_cell(rect.right() - 1, row, "…", 1, style);
                        }
                        break;
                    }
                    TextWrap::None => break,
                }
            }
            if visible.contains(col, row) && col.saturating_add(u16::from(width)) <= visible.right()
            {
                grid.set_cell(col, row, grapheme, width, style);
            }
            col = col.saturating_add(u16::from(width));
        }
        row = row.saturating_add(1);
    }
}

fn paint_leaf_content(
    focused: Option<ElementId>,
    tick: u64,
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
            draw_text(grid, inner, clip, text, style, node.spec.style.wrap);
        }
        NodeKind::TextInput {
            value,
            placeholder,
            caret,
            focused: prop_focused,
            ..
        } => {
            let is_focused = *prop_focused || focused == Some(node.id);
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
            draw_text(grid, inner, clip, display, text_style, TextWrap::Wrap);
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
        NodeKind::MatrixRain { tick: base_tick } => {
            paint_matrix_rain(inner, clip, style, base_tick.wrapping_add(tick), grid);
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

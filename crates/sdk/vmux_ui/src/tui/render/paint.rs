use bevy_ecs::prelude::{Entity, Query};
use dioxus_core::ElementId;
use unicode_segmentation::UnicodeSegmentation;
use vmux_flex::ComputedNode;

use crate::tui::dom::{TuiDomNode, TuiDomTree};
use crate::tui::elements::NodeKind;
use crate::tui::grid::{CellGrid, CellRect, GridLayout, HitRegion, TextCells, TuiHitMap};
use crate::tui::style::{BorderStyle, CellStyle, Color, Overflow, TextWrap};

use super::TuiNodeIndex;

pub(super) struct PaintedTuiTree;

impl
    From<(
        &TuiNodeIndex,
        &Query<'_, '_, &ComputedNode>,
        (Entity, Option<ElementId>, u64),
        &TuiDomTree,
        CellRect,
        (&mut CellGrid, &mut TuiHitMap),
    )> for PaintedTuiTree
{
    fn from(
        (index, computed, (page, focused, tick), tree, root_clip, (grid, hits)): (
            &TuiNodeIndex,
            &Query<'_, '_, &ComputedNode>,
            (Entity, Option<ElementId>, u64),
            &TuiDomTree,
            CellRect,
            (&mut CellGrid, &mut TuiHitMap),
        ),
    ) -> Self {
        let mut stack = vec![(ElementId(0), (0, 0), root_clip, CellStyle::default(), 0i32)];
        while let Some((element, scroll_offset, clip, inherited, base_z)) = stack.pop() {
            let Some(node) = tree.node(element) else {
                continue;
            };
            if node.placeholder || node.spec.style.display == vmux_flex::Display::None {
                continue;
            }
            let Some(entity) = index.entities.get(&(page, element)).copied() else {
                continue;
            };
            let Ok(layout) = computed.get(entity) else {
                continue;
            };
            let raw = CellRect::from_computed(layout);
            let (left, top) = (
                i32::from(raw.x) - scroll_offset.0,
                i32::from(raw.y) - scroll_offset.1,
            );
            let (right, bottom) = (left + i32::from(raw.width), top + i32::from(raw.height));
            let bounds = (left, top, right, bottom);
            let rect = CellRect::from_signed_bounds(left, top, right, bottom);
            let z_index = base_z.saturating_add(node.spec.style.z_index);
            let style = CellStyle::from((node.spec.style.cell, inherited));

            if matches!(node.spec.kind, NodeKind::Modal { backdrop: true }) {
                let _ = BoxPainter::from(&mut *grid);
            }

            let visible = rect.intersect(clip);
            if right > 0 && bottom > 0 && !visible.is_empty() {
                if style.bg != Color::Reset || matches!(node.spec.kind, NodeKind::Modal { .. }) {
                    let _ = BoxPainter::from((clip, &mut *grid, rect, style));
                }
                let _ = BoxPainter::from((
                    clip,
                    &mut *grid,
                    bounds,
                    node.spec.style.border,
                    node.spec.style.border_color,
                    style.bg,
                ));
                hits.regions.push(HitRegion {
                    element,
                    rect: visible,
                    z_index,
                    focusable: node.spec.focusable,
                    scrollable: matches!(node.spec.kind, NodeKind::ScrollView { .. }),
                });
                let _ = LeafPainter::from((node, focused, tick, bounds, clip, style, &mut *grid));
            }

            let inset = i32::from(u16::from(node.spec.style.border));
            let child_clip = ChildClip::from((clip, node.spec.style.overflow, inset, bounds)).0;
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
            children.sort_by_key(|child| tree.node(*child).map_or(0, |n| n.spec.style.z_index));
            for child in children.into_iter().rev() {
                stack.push((child, next_scroll, child_clip, style, z_index));
            }
        }
        Self
    }
}

#[derive(Clone, Copy)]
struct ChildClip(CellRect);

impl From<(CellRect, Overflow, i32, (i32, i32, i32, i32))> for ChildClip {
    fn from(
        (clip, overflow, inset, bounds): (CellRect, Overflow, i32, (i32, i32, i32, i32)),
    ) -> Self {
        if matches!(overflow, Overflow::Clip | Overflow::Scroll) || inset > 0 {
            Self(
                CellRect::from_signed_bounds(
                    bounds.0 + inset,
                    bounds.1 + inset,
                    bounds.2 - inset,
                    bounds.3 - inset,
                )
                .intersect(clip),
            )
        } else {
            Self(clip)
        }
    }
}

struct BoxPainter;

impl From<&mut CellGrid> for BoxPainter {
    fn from(grid: &mut CellGrid) -> Self {
        let bounds = CellRect::from(&*grid);
        let layout = GridLayout::for_grid(grid);
        for row in 0..bounds.height {
            for col in 0..bounds.width {
                if let Some(cell) = layout.cell(grid, col, row).cloned()
                    && !cell.continuation
                {
                    let mut dimmed = cell.style;
                    dimmed.modifiers.dim = true;
                    layout.write_cell(grid, col, row, &cell.symbol, cell.width, dimmed);
                }
            }
        }
        Self
    }
}

impl From<(CellRect, &mut CellGrid, CellRect, CellStyle)> for BoxPainter {
    fn from((clip, grid, rect, style): (CellRect, &mut CellGrid, CellRect, CellStyle)) -> Self {
        let area = rect.intersect(clip).intersect(CellRect::from(&*grid));
        for row in area.y..area.bottom() {
            for col in area.x..area.right() {
                GridLayout::for_grid(grid).write_cell(grid, col, row, " ", 1, style);
            }
        }
        Self
    }
}

impl
    From<(
        CellRect,
        &mut CellGrid,
        (i32, i32, i32, i32),
        BorderStyle,
        Color,
        Color,
    )> for BoxPainter
{
    fn from(
        (clip_rect, grid, bounds, border, border_color, bg): (
            CellRect,
            &mut CellGrid,
            (i32, i32, i32, i32),
            BorderStyle,
            Color,
            Color,
        ),
    ) -> Self {
        let Some((tl, tr, bl, br, h, v)) = Option::<(
            &'static str,
            &'static str,
            &'static str,
            &'static str,
            &'static str,
            &'static str,
        )>::from(border) else {
            return Self;
        };
        let (left, top, right, bottom) = bounds;
        if right - left < 2 || bottom - top < 2 {
            return Self;
        }
        let style = CellStyle {
            fg: border_color,
            bg,
            ..CellStyle::default()
        };
        let clip = clip_rect.intersect(CellRect::from(&*grid));
        if clip.is_empty() {
            return Self;
        }
        let right_edge = right - 1;
        let bottom_edge = bottom - 1;
        for (col, row, glyph) in [
            (left, top, tl),
            (right_edge, top, tr),
            (left, bottom_edge, bl),
            (right_edge, bottom_edge, br),
        ] {
            if let (Ok(c), Ok(r)) = (u16::try_from(col), u16::try_from(row))
                && clip.contains(c, r)
            {
                GridLayout::for_grid(grid).write_cell(grid, c, r, glyph, 1, style);
            }
        }
        let h_start = (left + 1).max(i32::from(clip.x));
        let h_end = right_edge.min(i32::from(clip.right()));
        for col in h_start..h_end {
            let c = col as u16;
            if let Ok(r) = u16::try_from(top)
                && clip.contains(c, r)
            {
                GridLayout::for_grid(grid).write_cell(grid, c, r, h, 1, style);
            }
            if let Ok(r) = u16::try_from(bottom_edge)
                && clip.contains(c, r)
            {
                GridLayout::for_grid(grid).write_cell(grid, c, r, h, 1, style);
            }
        }
        let v_start = (top + 1).max(i32::from(clip.y));
        let v_end = bottom_edge.min(i32::from(clip.bottom()));
        for row in v_start..v_end {
            let r = row as u16;
            if let Ok(c) = u16::try_from(left)
                && clip.contains(c, r)
            {
                GridLayout::for_grid(grid).write_cell(grid, c, r, v, 1, style);
            }
            if let Ok(c) = u16::try_from(right_edge)
                && clip.contains(c, r)
            {
                GridLayout::for_grid(grid).write_cell(grid, c, r, v, 1, style);
            }
        }
        Self
    }
}

struct TextPainter;

impl
    From<(
        CellRect,
        &mut CellGrid,
        (i32, i32, i32, i32),
        &str,
        CellStyle,
        TextWrap,
    )> for TextPainter
{
    fn from(
        (clip, grid, bounds, text, style, wrap): (
            CellRect,
            &mut CellGrid,
            (i32, i32, i32, i32),
            &str,
            CellStyle,
            TextWrap,
        ),
    ) -> Self {
        let (left, top, right, bottom) = bounds;
        let visible = CellRect::from_signed_bounds(left, top, right, bottom)
            .intersect(clip)
            .intersect(CellRect::from(&*grid));
        if visible.is_empty() {
            return Self;
        }
        let mut row = top;
        for line in text.split('\n') {
            if row >= bottom {
                break;
            }
            let mut col = left;
            for grapheme in line.graphemes(true) {
                let width = TextCells(grapheme).grapheme_width();
                if width == 0 {
                    continue;
                }
                let width_i32 = i32::from(width);
                if col + width_i32 > right {
                    match wrap {
                        TextWrap::Wrap if col > left => {
                            row += 1;
                            if row >= bottom {
                                return Self;
                            }
                            col = left;
                        }
                        TextWrap::Wrap => {}
                        TextWrap::Truncate => {
                            if right > left
                                && let (Ok(c), Ok(r)) =
                                    (u16::try_from(right - 1), u16::try_from(row))
                                && visible.contains(c, r)
                            {
                                GridLayout::for_grid(grid).write_cell(grid, c, r, "…", 1, style);
                            }
                            break;
                        }
                        TextWrap::None => break,
                    }
                }
                if let (Ok(c), Ok(r)) = (u16::try_from(col), u16::try_from(row))
                    && visible.contains(c, r)
                    && c.saturating_add(u16::from(width)) <= visible.right()
                {
                    GridLayout::for_grid(grid).write_cell(grid, c, r, grapheme, width, style);
                }
                col += width_i32;
            }
            row += 1;
        }
        Self
    }
}

impl From<(CellRect, CellRect, CellStyle, u64, &mut CellGrid)> for TextPainter {
    fn from(
        (clip, rect, style, tick, grid): (CellRect, CellRect, CellStyle, u64, &mut CellGrid),
    ) -> Self {
        const GLYPHS: [&str; 8] = ["⠁", "⠃", "⠇", "⡇", "⣇", "⣧", "⣷", "⣿"];
        let area = rect.intersect(clip).intersect(CellRect::from(&*grid));
        for row in area.y..area.bottom() {
            for col in area.x..area.right() {
                let phase = (u64::from(col) * 7 + u64::from(row) * 3 + tick) % 16;
                if phase < 8 {
                    let mut cell_style = style;
                    cell_style.modifiers.dim = phase > 3;
                    GridLayout::for_grid(grid).write_cell(
                        grid,
                        col,
                        row,
                        GLYPHS[phase as usize],
                        1,
                        cell_style,
                    );
                }
            }
        }
        Self
    }
}

struct WrappedCursor(i32, i32);

impl From<(&str, (i32, i32, i32, i32))> for WrappedCursor {
    fn from((text, bounds): (&str, (i32, i32, i32, i32))) -> Self {
        let (left, top, right, bottom) = bounds;
        let mut row = top;
        let mut col = left;
        let mut lines = text.split('\n').peekable();
        while let Some(line) = lines.next() {
            for grapheme in line.graphemes(true) {
                let width = i32::from(TextCells(grapheme).grapheme_width());
                if width == 0 {
                    continue;
                }
                if col + width > right {
                    row += 1;
                    col = left;
                }
                col += width;
            }
            if lines.peek().is_some() {
                row += 1;
                col = left;
            }
        }
        if col >= right && right > left && row + 1 < bottom {
            row += 1;
            col = left;
        }
        Self(col.min(right - 1), row.min(bottom - 1))
    }
}

struct LeafPainter;

impl
    From<(
        &TuiDomNode,
        Option<ElementId>,
        u64,
        (i32, i32, i32, i32),
        CellRect,
        CellStyle,
        &mut CellGrid,
    )> for LeafPainter
{
    fn from(
        (node, focused, tick, bounds, clip, style, grid): (
            &TuiDomNode,
            Option<ElementId>,
            u64,
            (i32, i32, i32, i32),
            CellRect,
            CellStyle,
            &mut CellGrid,
        ),
    ) -> Self {
        let inset = i32::from(u16::from(node.spec.style.border));
        let inner_bounds = (
            bounds.0 + inset,
            bounds.1 + inset,
            bounds.2 - inset,
            bounds.3 - inset,
        );
        match &node.spec.kind {
            NodeKind::Text(text) => {
                let _ = TextPainter::from((
                    clip,
                    grid,
                    inner_bounds,
                    text.as_str(),
                    style,
                    node.spec.style.wrap,
                ));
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
                    muted.modifiers.dim = true;
                    (placeholder.as_str(), muted)
                } else {
                    (value.as_str(), style)
                };
                let _ = TextPainter::from((
                    clip,
                    &mut *grid,
                    inner_bounds,
                    display,
                    text_style,
                    TextWrap::Wrap,
                ));
                if is_focused && inner_bounds.2 > inner_bounds.0 && inner_bounds.3 > inner_bounds.1
                {
                    let mut byte = node.caret_override.unwrap_or(*caret).min(value.len());
                    while byte > 0 && !value.is_char_boundary(byte) {
                        byte -= 1;
                    }
                    let prefix = value.get(..byte).unwrap_or(value.as_str());
                    let WrappedCursor(cx, cy) = WrappedCursor::from((prefix, inner_bounds));
                    if let (Ok(cx), Ok(cy)) = (u16::try_from(cx), u16::try_from(cy))
                        && clip.contains(cx, cy)
                    {
                        grid.cursor = Some((cx, cy));
                    }
                }
            }
            NodeKind::Rule { vertical } => {
                let glyph = if *vertical { "│" } else { "─" };
                let visible = CellRect::from_signed_bounds(bounds.0, bounds.1, bounds.2, bounds.3)
                    .intersect(clip);
                for row in visible.y..visible.bottom() {
                    for col in visible.x..visible.right() {
                        GridLayout::for_grid(grid).write_cell(grid, col, row, glyph, 1, style);
                    }
                }
            }
            NodeKind::MatrixRain { tick: base_tick } => {
                let inner = CellRect::from_signed_bounds(
                    inner_bounds.0,
                    inner_bounds.1,
                    inner_bounds.2,
                    inner_bounds.3,
                );
                let _ = TextPainter::from((clip, inner, style, base_tick.wrapping_add(tick), grid));
            }
            NodeKind::Box | NodeKind::ScrollView { .. } | NodeKind::Modal { .. } => {}
        }
        Self
    }
}

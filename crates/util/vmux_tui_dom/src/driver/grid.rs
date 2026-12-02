use bevy_ecs::prelude::Component;
use dioxus_core::ElementId;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;
use vmux_flex::ComputedNode;

use crate::style::{BorderStyle, CellStyle, Color, TextWrap};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CellRect {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

impl CellRect {
    pub fn from_computed(node: &ComputedNode) -> Self {
        let min = node.min();
        let x = min.x.max(0.0).round() as u16;
        let y = min.y.max(0.0).round() as u16;
        let width = node.size.x.max(0.0).round() as u16;
        let height = node.size.y.max(0.0).round() as u16;
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(self) -> u16 {
        self.x.saturating_add(self.width)
    }

    pub fn bottom(self) -> u16 {
        self.y.saturating_add(self.height)
    }

    pub fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }

    pub fn contains(self, col: u16, row: u16) -> bool {
        col >= self.x && col < self.right() && row >= self.y && row < self.bottom()
    }

    pub fn intersect(self, other: Self) -> Self {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        Self {
            x,
            y,
            width: right.saturating_sub(x),
            height: bottom.saturating_sub(y),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub symbol: String,
    pub width: u8,
    pub style: CellStyle,
    pub continuation: bool,
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            symbol: " ".to_string(),
            width: 1,
            style: CellStyle::default(),
            continuation: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HitRegion {
    pub element: ElementId,
    pub rect: CellRect,
    pub z_index: i32,
    pub focusable: bool,
    pub scrollable: bool,
}

#[derive(Component, Clone, Debug)]
pub struct CellGrid {
    cols: u16,
    rows: u16,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    front: Vec<Cell>,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    back: Vec<Cell>,
    hits: Vec<HitRegion>,
    cursor: Option<(u16, u16)>,
    full_redraw: bool,
}

impl CellGrid {
    pub fn new(cols: u16, rows: u16) -> Self {
        let len = usize::from(cols) * usize::from(rows);
        Self {
            cols,
            rows,
            front: vec![Cell::default(); len],
            back: vec![Cell::default(); len],
            hits: Vec::new(),
            cursor: None,
            full_redraw: true,
        }
    }

    pub fn cols(&self) -> u16 {
        self.cols
    }

    pub fn rows(&self) -> u16 {
        self.rows
    }

    pub fn bounds(&self) -> CellRect {
        CellRect {
            x: 0,
            y: 0,
            width: self.cols,
            height: self.rows,
        }
    }

    pub fn cursor(&self) -> Option<(u16, u16)> {
        self.cursor
    }

    pub fn set_cursor(&mut self, cursor: Option<(u16, u16)>) {
        self.cursor = cursor;
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        if self.cols == cols && self.rows == rows {
            return;
        }
        self.cols = cols;
        self.rows = rows;
        let len = usize::from(cols) * usize::from(rows);
        self.front = vec![Cell::default(); len];
        self.back = vec![Cell::default(); len];
        self.hits.clear();
        self.full_redraw = true;
    }

    pub fn begin_frame(&mut self) {
        self.back.fill(Cell::default());
        self.hits.clear();
        self.cursor = None;
    }

    pub fn record_hit(&mut self, region: HitRegion) {
        if !region.rect.is_empty() {
            self.hits.push(region);
        }
    }

    pub fn hit_test(&self, col: u16, row: u16) -> Option<HitRegion> {
        let mut best: Option<(usize, HitRegion)> = None;
        for (order, region) in self.hits.iter().copied().enumerate() {
            if !region.rect.contains(col, row) {
                continue;
            }
            let replace = match best {
                None => true,
                Some((best_order, best_region)) => {
                    region.z_index > best_region.z_index
                        || (region.z_index == best_region.z_index && order >= best_order)
                }
            };
            if replace {
                best = Some((order, region));
            }
        }
        best.map(|(_, region)| region)
    }

    pub fn hit_test_scrollable(&self, col: u16, row: u16) -> Option<HitRegion> {
        let mut best: Option<(usize, HitRegion)> = None;
        for (order, region) in self.hits.iter().copied().enumerate() {
            if !region.scrollable || !region.rect.contains(col, row) {
                continue;
            }
            let replace = match best {
                None => true,
                Some((best_order, best_region)) => {
                    region.z_index > best_region.z_index
                        || (region.z_index == best_region.z_index && order >= best_order)
                }
            };
            if replace {
                best = Some((order, region));
            }
        }
        best.map(|(_, region)| region)
    }

    pub fn cell(&self, col: u16, row: u16) -> Option<&Cell> {
        let idx = self.index(col, row)?;
        self.back.get(idx)
    }

    pub fn set_cell(&mut self, col: u16, row: u16, symbol: &str, width: u8, style: CellStyle) {
        let Some(idx) = self.index(col, row) else {
            return;
        };
        if self.back[idx].continuation
            && col > 0
            && let Some(prev) = self.index(col - 1, row)
        {
            self.back[prev] = Cell {
                style: self.back[prev].style,
                ..Cell::default()
            };
        }
        if self.back[idx].width > 1
            && let Some(next) = self.index(col + 1, row)
        {
            self.back[next] = Cell {
                style: self.back[next].style,
                ..Cell::default()
            };
        }
        if width > 1 {
            if col + 1 >= self.cols {
                self.back[idx] = Cell {
                    style,
                    ..Cell::default()
                };
                return;
            }
            if let Some(next) = self.index(col + 1, row) {
                if self.back[next].width > 1
                    && let Some(after) = self.index(col + 2, row)
                {
                    self.back[after] = Cell {
                        style: self.back[after].style,
                        ..Cell::default()
                    };
                }
                self.back[next] = Cell {
                    symbol: String::new(),
                    width: 0,
                    style,
                    continuation: true,
                };
            }
        }
        self.back[idx] = Cell {
            symbol: symbol.to_string(),
            width,
            style,
            continuation: false,
        };
    }

    pub fn fill_rect(&mut self, rect: CellRect, clip: CellRect, style: CellStyle) {
        let area = rect.intersect(clip).intersect(self.bounds());
        for row in area.y..area.bottom() {
            for col in area.x..area.right() {
                self.set_cell(col, row, " ", 1, style);
            }
        }
    }

    pub fn draw_border(
        &mut self,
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
        let clip = clip.intersect(self.bounds());
        let right = rect.right() - 1;
        let bottom = rect.bottom() - 1;
        for (col, row, glyph) in [
            (rect.x, rect.y, tl),
            (right, rect.y, tr),
            (rect.x, bottom, bl),
            (right, bottom, br),
        ] {
            if clip.contains(col, row) {
                self.set_cell(col, row, glyph, 1, style);
            }
        }
        for col in (rect.x + 1)..right {
            if clip.contains(col, rect.y) {
                self.set_cell(col, rect.y, h, 1, style);
            }
            if clip.contains(col, bottom) {
                self.set_cell(col, bottom, h, 1, style);
            }
        }
        for row in (rect.y + 1)..bottom {
            if clip.contains(rect.x, row) {
                self.set_cell(rect.x, row, v, 1, style);
            }
            if clip.contains(right, row) {
                self.set_cell(right, row, v, 1, style);
            }
        }
    }

    pub fn draw_text(
        &mut self,
        rect: CellRect,
        clip: CellRect,
        text: &str,
        style: CellStyle,
        wrap: TextWrap,
    ) {
        let visible = rect.intersect(clip).intersect(self.bounds());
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
                                self.set_cell(rect.right() - 1, row, "…", 1, style);
                            }
                            break;
                        }
                        TextWrap::None => break,
                    }
                }
                if visible.contains(col, row)
                    && col.saturating_add(u16::from(width)) <= visible.right()
                {
                    self.set_cell(col, row, grapheme, width, style);
                }
                col = col.saturating_add(u16::from(width));
            }
            row = row.saturating_add(1);
        }
    }

    pub fn diff(&self) -> Vec<(u16, u16, &Cell)> {
        let mut changes = Vec::new();
        for row in 0..self.rows {
            for col in 0..self.cols {
                let idx = usize::from(row) * usize::from(self.cols) + usize::from(col);
                let next = &self.back[idx];
                if next.continuation {
                    continue;
                }
                if self.full_redraw || self.front[idx] != *next {
                    changes.push((col, row, next));
                }
            }
        }
        changes
    }

    pub fn commit(&mut self) {
        self.front.clone_from(&self.back);
        self.full_redraw = false;
    }

    pub fn row_text(&self, row: u16) -> String {
        if row >= self.rows {
            return String::new();
        }
        let mut line = String::new();
        for col in 0..self.cols {
            let idx = usize::from(row) * usize::from(self.cols) + usize::from(col);
            let cell = &self.back[idx];
            if !cell.continuation {
                line.push_str(&cell.symbol);
            }
        }
        line.trim_end().to_string()
    }

    pub fn plain_text(&self) -> String {
        (0..self.rows)
            .map(|row| self.row_text(row))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn index(&self, col: u16, row: u16) -> Option<usize> {
        (col < self.cols && row < self.rows)
            .then(|| usize::from(row) * usize::from(self.cols) + usize::from(col))
    }
}

pub fn grapheme_cells(grapheme: &str) -> u8 {
    let width = UnicodeWidthStr::width(grapheme);
    u8::try_from(width.min(2)).unwrap_or(1)
}

pub fn measure_text(text: &str) -> (u16, u16) {
    let mut max_width = 0usize;
    let mut lines = 0usize;
    for line in text.split('\n') {
        lines += 1;
        let width: usize = line
            .graphemes(true)
            .map(|grapheme| usize::from(grapheme_cells(grapheme)))
            .sum();
        max_width = max_width.max(width);
    }
    (
        u16::try_from(max_width).unwrap_or(u16::MAX),
        u16::try_from(lines.max(1)).unwrap_or(u16::MAX),
    )
}

use bevy_ecs::prelude::Component;
use dioxus_core::ElementId;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;
use vmux_flex::ComputedNode;

use crate::style::CellStyle;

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
        Self {
            x: min.x.max(0.0).round() as u16,
            y: min.y.max(0.0).round() as u16,
            width: node.size.x.max(0.0).round() as u16,
            height: node.size.y.max(0.0).round() as u16,
        }
    }

    pub(crate) fn from_signed_bounds(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        if right <= 0 || bottom <= 0 || left >= i32::from(u16::MAX) || top >= i32::from(u16::MAX) {
            return Self::default();
        }
        let x = left.max(0);
        let y = top.max(0);
        Self {
            x: x as u16,
            y: y as u16,
            width: (right - x).clamp(0, i32::from(u16::MAX)) as u16,
            height: (bottom - y).clamp(0, i32::from(u16::MAX)) as u16,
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

#[derive(Component, Clone, Debug, Default)]
pub struct TuiHitMap {
    regions: Vec<HitRegion>,
}

impl TuiHitMap {
    pub fn clear(&mut self) {
        self.regions.clear();
    }

    pub fn record(&mut self, region: HitRegion) {
        if !region.rect.is_empty() {
            self.regions.push(region);
        }
    }

    pub fn hit_test(&self, col: u16, row: u16) -> Option<HitRegion> {
        self.find(col, row, false)
    }

    pub fn hit_test_scrollable(&self, col: u16, row: u16) -> Option<HitRegion> {
        self.find(col, row, true)
    }

    fn find(&self, col: u16, row: u16, scrollable_only: bool) -> Option<HitRegion> {
        let mut best: Option<(usize, HitRegion)> = None;
        for (order, region) in self.regions.iter().copied().enumerate() {
            if (scrollable_only && !region.scrollable) || !region.rect.contains(col, row) {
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
}

#[derive(Component, Clone, Debug)]
pub struct CellGrid {
    pub(crate) cols: u16,
    pub(crate) rows: u16,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    pub(crate) front: Vec<Cell>,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    pub(crate) back: Vec<Cell>,
    cursor: Option<(u16, u16)>,
    pub(crate) full_redraw: bool,
}

impl CellGrid {
    pub fn new(cols: u16, rows: u16) -> Self {
        let len = usize::from(cols) * usize::from(rows);
        Self {
            cols,
            rows,
            front: vec![Cell::default(); len],
            back: vec![Cell::default(); len],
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
        let len = usize::from(cols) * usize::from(rows);
        self.cols = cols;
        self.rows = rows;
        self.front = vec![Cell::default(); len];
        self.back = vec![Cell::default(); len];
        self.full_redraw = true;
    }

    pub fn begin_frame(&mut self) {
        self.back.fill(Cell::default());
        self.cursor = None;
    }

    pub fn cell(&self, col: u16, row: u16) -> Option<&Cell> {
        self.back.get(grid_index(self.cols, self.rows, col, row)?)
    }

    pub fn set_cell(&mut self, col: u16, row: u16, symbol: &str, width: u8, style: CellStyle) {
        write_grid_cell(self, col, row, symbol, width, style);
    }

    pub fn commit(&mut self) {
        self.front.clone_from(&self.back);
        self.full_redraw = false;
    }

    pub fn plain_text(&self) -> String {
        (0..self.rows)
            .map(|row| format_grid_row(self, row))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn grid_index(cols: u16, rows: u16, col: u16, row: u16) -> Option<usize> {
    (col < cols && row < rows).then(|| usize::from(row) * usize::from(cols) + usize::from(col))
}

fn write_grid_cell(
    grid: &mut CellGrid,
    col: u16,
    row: u16,
    symbol: &str,
    width: u8,
    style: CellStyle,
) {
    let Some(idx) = grid_index(grid.cols, grid.rows, col, row) else {
        return;
    };
    if grid.back[idx].continuation
        && col > 0
        && let Some(prev) = grid_index(grid.cols, grid.rows, col - 1, row)
    {
        grid.back[prev] = Cell {
            style: grid.back[prev].style,
            ..Cell::default()
        };
    }
    if grid.back[idx].width > 1
        && let Some(next) = grid_index(grid.cols, grid.rows, col + 1, row)
    {
        grid.back[next] = Cell {
            style: grid.back[next].style,
            ..Cell::default()
        };
    }
    if width > 1 {
        if col + 1 >= grid.cols {
            grid.back[idx] = Cell {
                style,
                ..Cell::default()
            };
            return;
        }
        if let Some(next) = grid_index(grid.cols, grid.rows, col + 1, row) {
            if grid.back[next].width > 1
                && let Some(after) = grid_index(grid.cols, grid.rows, col + 2, row)
            {
                grid.back[after] = Cell {
                    style: grid.back[after].style,
                    ..Cell::default()
                };
            }
            grid.back[next] = Cell {
                symbol: String::new(),
                width: 0,
                style,
                continuation: true,
            };
        }
    }
    grid.back[idx] = Cell {
        symbol: symbol.to_string(),
        width,
        style,
        continuation: false,
    };
}

fn format_grid_row(grid: &CellGrid, row: u16) -> String {
    let start = usize::from(row) * usize::from(grid.cols);
    let mut line = String::new();
    for cell in &grid.back[start..start + usize::from(grid.cols)] {
        if !cell.continuation {
            line.push_str(&cell.symbol);
        }
    }
    line.trim_end().to_string()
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

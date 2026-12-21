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
        let min = vmux_flex::ComputedNodeOps(node).min();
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
    pub regions: Vec<HitRegion>,
}

#[derive(Clone, Copy)]
pub struct HitTest {
    pub col: u16,
    pub row: u16,
    pub scrollable_only: bool,
}

impl HitTest {
    pub fn find(self, regions: &[HitRegion]) -> Option<HitRegion> {
        let mut best: Option<(usize, HitRegion)> = None;
        for (order, region) in regions.iter().copied().enumerate() {
            if (self.scrollable_only && !region.scrollable)
                || !region.rect.contains(self.col, self.row)
            {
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
    pub cols: u16,
    pub rows: u16,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    pub front: Vec<Cell>,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    pub back: Vec<Cell>,
    pub cursor: Option<(u16, u16)>,
    pub committed_cursor: Option<(u16, u16)>,
    pub full_redraw: bool,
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
            committed_cursor: None,
            full_redraw: true,
        }
    }
}

#[derive(Clone, Copy)]
pub struct CellGridOps<'a>(pub &'a CellGrid);

impl<'a> CellGridOps<'a> {
    pub fn bounds(self) -> CellRect {
        CellRect {
            x: 0,
            y: 0,
            width: self.0.cols,
            height: self.0.rows,
        }
    }

    pub fn cell(self, col: u16, row: u16) -> Option<&'a Cell> {
        self.0.back.get(
            GridLayout {
                cols: self.0.cols,
                rows: self.0.rows,
            }
            .index(col, row)?,
        )
    }

    pub fn plain_text(self) -> String {
        let layout = GridLayout {
            cols: self.0.cols,
            rows: self.0.rows,
        };
        (0..self.0.rows)
            .map(|row| layout.format_row(self.0, row))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[derive(Clone, Copy)]
pub struct GridLayout {
    pub cols: u16,
    pub rows: u16,
}

impl GridLayout {
    pub fn for_grid(grid: &CellGrid) -> Self {
        Self {
            cols: grid.cols,
            rows: grid.rows,
        }
    }

    fn index(self, col: u16, row: u16) -> Option<usize> {
        (col < self.cols && row < self.rows)
            .then(|| usize::from(row) * usize::from(self.cols) + usize::from(col))
    }

    pub fn write_cell(
        self,
        grid: &mut CellGrid,
        col: u16,
        row: u16,
        symbol: &str,
        width: u8,
        style: CellStyle,
    ) {
        let Some(idx) = self.index(col, row) else {
            return;
        };
        if grid.back[idx].continuation
            && col > 0
            && let Some(prev) = self.index(col - 1, row)
        {
            grid.back[prev] = Cell {
                style: grid.back[prev].style,
                ..Cell::default()
            };
        }
        if grid.back[idx].width > 1
            && let Some(next) = self.index(col + 1, row)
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
            if let Some(next) = self.index(col + 1, row) {
                if grid.back[next].width > 1
                    && let Some(after) = self.index(col + 2, row)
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

    fn format_row(self, grid: &CellGrid, row: u16) -> String {
        let start = usize::from(row) * usize::from(self.cols);
        let mut line = String::new();
        for cell in &grid.back[start..start + usize::from(self.cols)] {
            if !cell.continuation {
                line.push_str(&cell.symbol);
            }
        }
        line.trim_end().to_string()
    }
}

#[derive(Clone, Copy)]
pub struct TextCells<'a>(pub &'a str);

impl TextCells<'_> {
    pub fn grapheme_width(self) -> u8 {
        let width = UnicodeWidthStr::width(self.0);
        u8::try_from(width.min(2)).unwrap_or(1)
    }

    pub fn measure(self) -> (u16, u16) {
        let mut max_width = 0usize;
        let mut lines = 0usize;
        for line in self.0.split('\n') {
            lines += 1;
            let width: usize = line
                .graphemes(true)
                .map(|grapheme| usize::from(Self(grapheme).grapheme_width()))
                .sum();
            max_width = max_width.max(width);
        }
        (
            u16::try_from(max_width).unwrap_or(u16::MAX),
            u16::try_from(lines.max(1)).unwrap_or(u16::MAX),
        )
    }

    pub fn measure_wrapped(self, max_width: u16) -> u16 {
        let limit = usize::from(max_width.max(1));
        let mut rows = 0usize;
        for line in self.0.split('\n') {
            rows += 1;
            let mut col = 0usize;
            for grapheme in line.graphemes(true) {
                let width = usize::from(Self(grapheme).grapheme_width());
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
        u16::try_from(rows.max(1)).unwrap_or(u16::MAX)
    }
}

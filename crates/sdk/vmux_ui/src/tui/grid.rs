use std::ops::BitAnd;

use bevy_ecs::prelude::Component;
use dioxus_core::ElementId;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;
use vmux_flex::ComputedNode;

use crate::tui::style::CellStyle;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CellRect {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

impl From<&ComputedNode> for CellRect {
    fn from(node: &ComputedNode) -> Self {
        let min = vmux_flex::NodeRect::from(node).min();
        Self {
            x: min.x.max(0.0).round() as u16,
            y: min.y.max(0.0).round() as u16,
            width: node.size.x.max(0.0).round() as u16,
            height: node.size.y.max(0.0).round() as u16,
        }
    }
}

impl From<(i32, i32, i32, i32)> for CellRect {
    fn from((left, top, right, bottom): (i32, i32, i32, i32)) -> Self {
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
}

impl BitAnd for CellRect {
    type Output = Self;

    fn bitand(self, other: Self) -> Self {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = self
            .x
            .saturating_add(self.width)
            .min(other.x.saturating_add(other.width));
        let bottom = self
            .y
            .saturating_add(self.height)
            .min(other.y.saturating_add(other.height));
        Self {
            x,
            y,
            width: right.saturating_sub(x),
            height: bottom.saturating_sub(y),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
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

impl TryFrom<(HitTest, &[HitRegion])> for HitRegion {
    type Error = ();

    fn try_from((test, regions): (HitTest, &[Self])) -> Result<Self, Self::Error> {
        let mut best: Option<(usize, Self)> = None;
        for (order, region) in regions.iter().copied().enumerate() {
            let contains = test.col >= region.rect.x
                && test.col < region.rect.x.saturating_add(region.rect.width)
                && test.row >= region.rect.y
                && test.row < region.rect.y.saturating_add(region.rect.height);
            if (test.scrollable_only && !region.scrollable) || !contains {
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
        best.map(|(_, region)| region).ok_or(())
    }
}

#[derive(Component, Clone, Debug)]
pub struct CellGrid {
    pub cols: u16,
    pub rows: u16,
    pub front: Vec<Cell>,
    pub back: Vec<Cell>,
    pub cursor: Option<(u16, u16)>,
    pub committed_cursor: Option<(u16, u16)>,
    pub full_redraw: bool,
}

impl From<(u16, u16)> for CellGrid {
    fn from((cols, rows): (u16, u16)) -> Self {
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

impl From<&CellGrid> for CellRect {
    fn from(grid: &CellGrid) -> Self {
        Self {
            x: 0,
            y: 0,
            width: grid.cols,
            height: grid.rows,
        }
    }
}

impl From<&CellGrid> for String {
    fn from(grid: &CellGrid) -> Self {
        let cols = usize::from(grid.cols);
        let mut lines = Vec::with_capacity(usize::from(grid.rows));
        for row in 0..grid.rows {
            let start = usize::from(row) * cols;
            let mut line = Self::new();
            for cell in &grid.back[start..start + cols] {
                if !cell.continuation {
                    line.push_str(&cell.symbol);
                }
            }
            lines.push(line.trim_end().to_string());
        }
        lines.join("\n")
    }
}

impl<'a> Extend<(u16, u16, &'a str, u8, CellStyle)> for CellGrid {
    fn extend<T: IntoIterator<Item = (u16, u16, &'a str, u8, CellStyle)>>(&mut self, iter: T) {
        let cols = usize::from(self.cols);
        for (col, row, symbol, width, style) in iter {
            if col >= self.cols || row >= self.rows {
                continue;
            }
            let idx = usize::from(row) * cols + usize::from(col);
            if self.back[idx].continuation && col > 0 {
                let prev = idx - 1;
                self.back[prev] = Cell {
                    style: self.back[prev].style,
                    ..Cell::default()
                };
            }
            if self.back[idx].width > 1 && col + 1 < self.cols {
                let next = idx + 1;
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
                    continue;
                }
                let next = idx + 1;
                if self.back[next].width > 1 && usize::from(col) + 2 < cols {
                    let after = idx + 2;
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
            self.back[idx] = Cell {
                symbol: symbol.to_string(),
                width,
                style,
                continuation: false,
            };
        }
    }
}

#[derive(Clone, Copy)]
pub struct GridLayout {
    pub cols: u16,
    pub rows: u16,
}

impl From<&CellGrid> for GridLayout {
    fn from(grid: &CellGrid) -> Self {
        Self {
            cols: grid.cols,
            rows: grid.rows,
        }
    }
}

#[derive(Clone, Copy)]
pub struct TextCells<'a>(pub &'a str);

impl From<TextCells<'_>> for u8 {
    fn from(cells: TextCells<'_>) -> Self {
        let width = UnicodeWidthStr::width(cells.0);
        Self::try_from(width.min(2)).unwrap_or(1)
    }
}

impl From<TextCells<'_>> for (u16, u16) {
    fn from(cells: TextCells<'_>) -> Self {
        let mut max_width = 0usize;
        let mut lines = 0usize;
        for line in cells.0.split('\n') {
            lines += 1;
            let width: usize = line
                .graphemes(true)
                .map(|grapheme| usize::from(u8::from(TextCells(grapheme))))
                .sum();
            max_width = max_width.max(width);
        }
        (
            u16::try_from(max_width).unwrap_or(u16::MAX),
            u16::try_from(lines.max(1)).unwrap_or(u16::MAX),
        )
    }
}

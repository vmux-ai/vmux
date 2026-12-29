use dioxus::html::geometry::ElementPoint;
use vmux_contract::event::{FileLine, FileLineLayout};

use crate::text::DisplayCells;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct CellMetrics {
    pub(super) narrow: f64,
    pub(super) wide: f64,
    pub(super) height: f64,
}

impl CellMetrics {
    pub(super) fn measured(self) -> bool {
        self.narrow > 0.0 && self.height > 0.0
    }

    pub(super) fn vars(self) -> String {
        if !self.measured() {
            return String::new();
        }
        format!("--cw:{}px;--ch:{}px;", self.narrow, self.height)
    }
}

pub(super) struct ColumnRuler<'a> {
    text: &'a str,
    metrics: CellMetrics,
}

impl<'a> From<(&'a str, CellMetrics, u16, u32)> for ColumnRuler<'a> {
    fn from((text, metrics, wrap_columns, index): (&'a str, CellMetrics, u16, u32)) -> Self {
        let columns = u32::from(wrap_columns);
        if columns == 0 || (index == 0 && columns >= DisplayCells::from(text).width()) {
            return Self::new(text, metrics);
        }
        let skip = index.saturating_mul(columns);
        let mut start = None;
        let mut end = text.len();
        let mut cells = 0;
        for (at, character) in text.char_indices() {
            if cells >= skip {
                start.get_or_insert(at);
            }
            if cells >= skip.saturating_add(columns) {
                end = at;
                break;
            }
            cells += DisplayCells::width_of(character);
        }
        let start = start.unwrap_or(text.len());
        Self::new(text.get(start..end.max(start)).unwrap_or(""), metrics)
    }
}

pub(super) struct PointerColumn(pub(super) f64, pub(super) u32);

impl From<(ElementPoint, f64, CellMetrics, &str, u16, bool)> for PointerColumn {
    fn from(
        (at, gutter, metrics, text, wrap_columns, snap): (
            ElementPoint,
            f64,
            CellMetrics,
            &str,
            u16,
            bool,
        ),
    ) -> Self {
        let x = at.x - gutter;
        if !metrics.measured() {
            return Self(x, 0);
        }
        let (segment, ruler) = if wrap_columns == 0 {
            (0, ColumnRuler::new(text, metrics))
        } else {
            let segment = (at.y.max(0.0) / metrics.height).floor() as u32;
            (
                segment,
                ColumnRuler::from((text, metrics, wrap_columns, segment)),
            )
        };
        let local = if x <= 0.0 {
            0
        } else {
            let mut cells = 0;
            let mut cursor_x = 0.0;
            let mut resolved = None;
            for character in ruler.text.chars() {
                let width = DisplayCells::width_of(character);
                if width == 0 {
                    continue;
                }
                let advance = match width {
                    2 if metrics.wide > 0.0 => metrics.wide,
                    2 => metrics.narrow * 2.0,
                    wide_cells => metrics.narrow * f64::from(wide_cells),
                };
                if x < cursor_x + advance {
                    if !snap {
                        resolved = Some(cells);
                    } else {
                        let into = (x - cursor_x) / advance;
                        resolved = Some(match into < 0.5 {
                            true => cells,
                            false => cells + width,
                        });
                    }
                    break;
                }
                cells += width;
                cursor_x += advance;
            }
            match resolved {
                Some(col) => col,
                None => {
                    let past = (x - cursor_x) / metrics.narrow;
                    let extra = match snap {
                        true => past.round(),
                        false => past.floor(),
                    };
                    cells + extra.max(0.0) as u32
                }
            }
        };
        if wrap_columns == 0 {
            return Self(x, local);
        }
        Self(
            x,
            segment * u32::from(wrap_columns) + local.min(u32::from(wrap_columns)),
        )
    }
}

impl<'a> ColumnRuler<'a> {
    pub(super) fn new(text: &'a str, metrics: CellMetrics) -> Self {
        Self { text, metrics }
    }

    pub(super) fn x_of_char(&self, char_col: u32) -> f64 {
        let mut seen = 0;
        let mut x = 0.0;
        for character in self.text.chars() {
            if seen >= char_col {
                return x;
            }
            seen += 1;
            x += match DisplayCells::width_of(character) {
                0 => 0.0,
                2 if self.metrics.wide > 0.0 => self.metrics.wide,
                2 => self.metrics.narrow * 2.0,
                cells => self.metrics.narrow * f64::from(cells),
            };
        }
        x + f64::from(char_col - seen) * self.metrics.narrow
    }
}

#[derive(Clone, Copy)]
pub(super) struct GutterWidth(pub(super) u32);

impl GutterWidth {
    pub(super) fn columns(self) -> usize {
        let digits = self.0.max(1).to_string().len();
        digits.max(3)
    }
}

pub(super) struct RowRuler<'a> {
    lines: &'a [FileLine],
    layouts: &'a [FileLineLayout],
    metrics: CellMetrics,
    wrap_columns: u16,
}

impl<'a> RowRuler<'a> {
    pub(super) fn new(
        lines: &'a [FileLine],
        layouts: &'a [FileLineLayout],
        metrics: CellMetrics,
        wrap_columns: u16,
    ) -> Self {
        Self {
            lines,
            layouts,
            metrics,
            wrap_columns,
        }
    }

    pub(super) fn x_of(&self, row: u32, col: u32) -> f64 {
        let m = self.metrics;
        let layout = self
            .layouts
            .iter()
            .find(|l| row >= l.row && row - l.row < l.rows as u32);
        let line = layout.and_then(|l| self.lines.iter().find(|f| f.line_no == l.line_no));
        let (Some(layout), Some(line)) = (layout, line) else {
            return f64::from(col) * m.narrow;
        };
        let text: String = line.spans.iter().map(|s| s.text.as_str()).collect();
        let ruler = ColumnRuler::from((text.as_str(), m, self.wrap_columns, row - layout.row));
        let wide = if m.wide > 0.0 { m.wide } else { m.narrow * 2.0 };
        let (mut cells, mut x) = (0, 0.0);
        for ch in ruler.text.chars() {
            if cells >= col {
                return x;
            }
            let w = DisplayCells::width_of(ch);
            let adv = if w == 2 { wide } else { m.narrow * w as f64 };
            if cells + w > col {
                return x + adv * f64::from(col - cells) / f64::from(w);
            }
            cells += w;
            x += adv;
        }
        x + f64::from(col.saturating_sub(cells)) * m.narrow
    }

    pub(super) fn width_between(&self, row: u32, start: u32, end: u32) -> f64 {
        (self.x_of(row, end) - self.x_of(row, start)).max(0.0)
    }

    pub(super) fn advance_at(&self, row: u32, col: u32) -> f64 {
        let m = self.metrics;
        let layout = self
            .layouts
            .iter()
            .find(|l| row >= l.row && row - l.row < l.rows as u32);
        let line = layout.and_then(|l| self.lines.iter().find(|f| f.line_no == l.line_no));
        let (Some(layout), Some(line)) = (layout, line) else {
            return m.narrow;
        };
        let text: String = line.spans.iter().map(|s| s.text.as_str()).collect();
        let ruler = ColumnRuler::from((text.as_str(), m, self.wrap_columns, row - layout.row));
        let wide = if m.wide > 0.0 { m.wide } else { m.narrow * 2.0 };
        let mut cells = 0;
        for ch in ruler.text.chars() {
            let w = DisplayCells::width_of(ch);
            if w > 0 && cells >= col {
                return if w == 2 { wide } else { m.narrow * w as f64 };
            }
            cells += w;
        }
        m.narrow
    }

    pub(super) fn row_of_char(&self, line_no: u32, char_col: u32) -> Option<u32> {
        let index = self.lines.iter().position(|line| line.line_no == line_no)?;
        let layout = self.layouts.get(index)?;
        if self.wrap_columns == 0 {
            return Some(layout.row);
        }
        let spans = &self.lines[index].spans;
        let text: String = spans.iter().map(|s| s.text.as_str()).collect();
        let mut cells = 0u32;
        for ch in text.chars().take(char_col as usize) {
            cells += DisplayCells::width_of(ch);
        }
        let seg = (cells / self.wrap_columns as u32).min(layout.rows.saturating_sub(1) as u32);
        Some(layout.row + seg)
    }

    pub(super) fn x_of_char(&self, line_no: u32, char_col: u32) -> f64 {
        if let Some(line) = self.lines.iter().find(|l| l.line_no == line_no) {
            let text: String = line.spans.iter().map(|s| s.text.as_str()).collect();
            return ColumnRuler::new(&text, self.metrics).x_of_char(char_col);
        }
        f64::from(char_col) * self.metrics.narrow
    }
}

#[cfg(test)]
mod tests {
    use vmux_contract::event::{FoldGutter, StyledSpan};

    use super::*;

    impl CellMetrics {
        const MENLO: Self = Self {
            narrow: 8.4287109375,
            wide: 14.0,
            height: 17.0,
        };
    }

    fn x_of(text: &str, col: u32, wrap_columns: u16, row: u32) -> f64 {
        let lines = [FileLine {
            line_no: 0,
            fold: FoldGutter::None,
            spans: vec![StyledSpan {
                text: text.to_string(),
                fg: [0, 0, 0],
                bold: false,
                italic: false,
            }],
            indent_levels: 0,
        }];
        let layouts = [FileLineLayout {
            line_no: 0,
            row: 0,
            rows: (row + 1) as u16,
        }];
        RowRuler::new(&lines, &layouts, CellMetrics::MENLO, wrap_columns).x_of(row, col)
    }

    fn col_at(text: &str, x: f64, snap: bool, wrap_columns: u16, row: u32) -> u32 {
        PointerColumn::from((
            ElementPoint::new(x, row as f64 * CellMetrics::MENLO.height),
            0.0,
            CellMetrics::MENLO,
            text,
            wrap_columns,
            snap,
        ))
        .1
    }

    #[test]
    fn gutter_width_has_a_three_character_minimum() {
        assert_eq!(GutterWidth(0).columns(), 3);
        assert_eq!(GutterWidth(9).columns(), 3);
        assert_eq!(GutterWidth(1000).columns(), 4);
        assert_eq!(GutterWidth(99999).columns(), 5);
    }

    #[test]
    fn a_wide_glyph_uses_its_measured_advance() {
        assert_eq!(
            x_of("今日の予定は？", 14, 0, 0),
            7.0 * CellMetrics::MENLO.wide
        );
        assert_eq!(
            x_of("今日の予定は？", 4, 0, 0),
            2.0 * CellMetrics::MENLO.wide
        );
        assert!(x_of("今日の予定は？", 14, 0, 0) < 14.0 * CellMetrics::MENLO.narrow);
    }

    #[test]
    fn a_mixed_line_round_trips_every_character_boundary() {
        let text = "ab今c😀d\u{0301}e";

        assert_eq!(DisplayCells::from(text).width(), 9);

        let mut boundaries = vec![0];
        let mut cells = 0;
        for character in text.chars() {
            cells += DisplayCells::width_of(character);
            boundaries.push(cells);
        }
        boundaries.dedup();

        for col in boundaries {
            let x = x_of(text, col, 0, 0);
            assert_eq!(col_at(text, x, true, 0, 0), col);
        }
    }

    #[test]
    fn a_column_inside_a_wide_glyph_snaps_out_to_a_boundary() {
        let text = "ab今c";

        assert_eq!(col_at(text, x_of(text, 3, 0, 0), true, 0, 0), 4);
        assert_eq!(col_at(text, x_of(text, 3, 0, 0), false, 0, 0), 2);
    }

    #[test]
    fn x_grows_with_every_column_that_has_width() {
        let text = "a今b";
        let widths = [
            x_of(text, 0, 0, 0),
            x_of(text, 1, 0, 0),
            x_of(text, 2, 0, 0),
            x_of(text, 3, 0, 0),
            x_of(text, 4, 0, 0),
        ];

        assert_eq!(widths[0], 0.0);
        assert_eq!(widths[1], CellMetrics::MENLO.narrow);
        assert_eq!(
            widths[2],
            CellMetrics::MENLO.narrow + CellMetrics::MENLO.wide / 2.0
        );
        assert_eq!(
            widths[3],
            CellMetrics::MENLO.narrow + CellMetrics::MENLO.wide
        );
        assert_eq!(
            widths[4],
            CellMetrics::MENLO.narrow * 2.0 + CellMetrics::MENLO.wide
        );
    }

    #[test]
    fn a_click_snaps_to_the_nearer_edge_of_a_wide_glyph() {
        let text = "今日";

        assert_eq!(col_at(text, CellMetrics::MENLO.wide * 0.4, true, 0, 0), 0);
        assert_eq!(col_at(text, CellMetrics::MENLO.wide * 0.6, true, 0, 0), 2);
        assert_eq!(col_at(text, CellMetrics::MENLO.wide * 0.6, false, 0, 0), 0);
        assert_eq!(col_at(text, CellMetrics::MENLO.wide * 1.6, false, 0, 0), 2);
    }

    #[test]
    fn a_click_past_the_end_counts_narrow_cells() {
        assert_eq!(
            col_at(
                "今",
                CellMetrics::MENLO.wide + CellMetrics::MENLO.narrow * 3.0,
                false,
                0,
                0,
            ),
            5
        );
    }

    #[test]
    fn a_wrapped_row_measures_only_its_own_segment() {
        assert_eq!(
            x_of("今日の予定は？", 4, 4, 1),
            2.0 * CellMetrics::MENLO.wide
        );
        assert_eq!(
            col_at("今日の予定は？", 2.0 * CellMetrics::MENLO.wide, true, 4, 1),
            8
        );
    }

    #[test]
    fn cell_and_character_columns_diverge_on_wide_text() {
        assert_eq!(DisplayCells::from("今日の予定は？").width(), 14);
        assert_eq!(DisplayCells::from("今日の予定は？").char_at(14), 7);
        assert_eq!(DisplayCells::from("今日の予定は？").char_at(4), 2);
        assert_eq!(DisplayCells::from("ab今").char_at(3), 2);
        assert_eq!(DisplayCells::from("ab今").char_at(4), 3);
    }
}

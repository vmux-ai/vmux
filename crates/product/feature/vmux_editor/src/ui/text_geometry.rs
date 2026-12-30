use dioxus::html::geometry::ElementPoint;
use vmux_contract::event::{FileLine, FileLineLayout};

#[cfg(test)]
use crate::text::CellCharIndex;
use crate::text::{CharCells, DisplayCells};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct CellMetrics {
    pub(super) narrow: f64,
    pub(super) wide: f64,
    pub(super) height: f64,
}

impl From<CellMetrics> for bool {
    fn from(metrics: CellMetrics) -> Self {
        metrics.narrow > 0.0 && metrics.height > 0.0
    }
}

impl From<CellMetrics> for String {
    fn from(metrics: CellMetrics) -> Self {
        if !bool::from(metrics) {
            return String::new();
        }
        format!("--cw:{}px;--ch:{}px;", metrics.narrow, metrics.height)
    }
}

pub(super) struct ColumnRuler<'a> {
    pub(super) text: &'a str,
}

impl<'a> From<(&'a str, u16, u32)> for ColumnRuler<'a> {
    fn from((text, wrap_columns, index): (&'a str, u16, u32)) -> Self {
        let columns = u32::from(wrap_columns);
        if columns == 0 || (index == 0 && columns >= u32::from(DisplayCells::from(text))) {
            return Self { text };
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
            cells += CharCells::from(character).0;
        }
        let start = start.unwrap_or(text.len());
        Self {
            text: text.get(start..end.max(start)).unwrap_or(""),
        }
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
        if !bool::from(metrics) {
            return Self(x, 0);
        }
        let (segment, ruler) = if wrap_columns == 0 {
            (0, ColumnRuler { text })
        } else {
            let segment = (at.y.max(0.0) / metrics.height).floor() as u32;
            (segment, ColumnRuler::from((text, wrap_columns, segment)))
        };
        let local = if x <= 0.0 {
            0
        } else {
            let mut cells = 0;
            let mut cursor_x = 0.0;
            let mut resolved = None;
            for character in ruler.text.chars() {
                let width = CharCells::from(character).0;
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

pub(super) struct CharColumnX(pub(super) f64);

impl From<(&str, CellMetrics, u32)> for CharColumnX {
    fn from((text, metrics, char_col): (&str, CellMetrics, u32)) -> Self {
        let mut seen = 0;
        let mut x = 0.0;
        for character in text.chars() {
            if seen >= char_col {
                return Self(x);
            }
            seen += 1;
            x += match CharCells::from(character).0 {
                0 => 0.0,
                2 if metrics.wide > 0.0 => metrics.wide,
                2 => metrics.narrow * 2.0,
                cells => metrics.narrow * f64::from(cells),
            };
        }
        Self(x + f64::from(char_col - seen) * metrics.narrow)
    }
}

#[derive(Clone, Copy)]
pub(super) struct GutterWidth(pub(super) u32);

impl From<GutterWidth> for usize {
    fn from(width: GutterWidth) -> Self {
        let digits = width.0.max(1).to_string().len();
        digits.max(3)
    }
}

#[derive(Clone, Copy)]
pub(super) struct RowRuler<'a> {
    pub(super) lines: &'a [FileLine],
    pub(super) layouts: &'a [FileLineLayout],
    pub(super) metrics: CellMetrics,
    pub(super) wrap_columns: u16,
}

pub(super) struct RowX(pub(super) f64);

impl From<(RowRuler<'_>, u32, u32)> for RowX {
    fn from((ruler, row, col): (RowRuler<'_>, u32, u32)) -> Self {
        let m = ruler.metrics;
        let layout = ruler
            .layouts
            .iter()
            .find(|l| row >= l.row && row - l.row < l.rows as u32);
        let line = layout.and_then(|l| ruler.lines.iter().find(|f| f.line_no == l.line_no));
        let (Some(layout), Some(line)) = (layout, line) else {
            return Self(f64::from(col) * m.narrow);
        };
        let text: String = line.spans.iter().map(|s| s.text.as_str()).collect();
        let column = ColumnRuler::from((text.as_str(), ruler.wrap_columns, row - layout.row));
        let wide = if m.wide > 0.0 { m.wide } else { m.narrow * 2.0 };
        let (mut cells, mut x) = (0, 0.0);
        for ch in column.text.chars() {
            if cells >= col {
                return Self(x);
            }
            let w = CharCells::from(ch).0;
            let adv = if w == 2 { wide } else { m.narrow * w as f64 };
            if cells + w > col {
                return Self(x + adv * f64::from(col - cells) / f64::from(w));
            }
            cells += w;
            x += adv;
        }
        Self(x + f64::from(col.saturating_sub(cells)) * m.narrow)
    }
}

pub(super) struct RowSpanWidth(pub(super) f64);

impl From<(RowRuler<'_>, u32, u32, u32)> for RowSpanWidth {
    fn from((ruler, row, start, end): (RowRuler<'_>, u32, u32, u32)) -> Self {
        Self((RowX::from((ruler, row, end)).0 - RowX::from((ruler, row, start)).0).max(0.0))
    }
}

pub(super) struct RowAdvance(pub(super) f64);

impl From<(RowRuler<'_>, u32, u32)> for RowAdvance {
    fn from((ruler, row, col): (RowRuler<'_>, u32, u32)) -> Self {
        let m = ruler.metrics;
        let layout = ruler
            .layouts
            .iter()
            .find(|l| row >= l.row && row - l.row < l.rows as u32);
        let line = layout.and_then(|l| ruler.lines.iter().find(|f| f.line_no == l.line_no));
        let (Some(layout), Some(line)) = (layout, line) else {
            return Self(m.narrow);
        };
        let text: String = line.spans.iter().map(|s| s.text.as_str()).collect();
        let column = ColumnRuler::from((text.as_str(), ruler.wrap_columns, row - layout.row));
        let wide = if m.wide > 0.0 { m.wide } else { m.narrow * 2.0 };
        let mut cells = 0;
        for ch in column.text.chars() {
            let w = CharCells::from(ch).0;
            if w > 0 && cells >= col {
                return Self(if w == 2 { wide } else { m.narrow * w as f64 });
            }
            cells += w;
        }
        Self(m.narrow)
    }
}

pub(super) struct CharRow(pub(super) Option<u32>);

impl From<(RowRuler<'_>, u32, u32)> for CharRow {
    fn from((ruler, line_no, char_col): (RowRuler<'_>, u32, u32)) -> Self {
        let Some(index) = ruler.lines.iter().position(|line| line.line_no == line_no) else {
            return Self(None);
        };
        let Some(layout) = ruler.layouts.get(index) else {
            return Self(None);
        };
        if ruler.wrap_columns == 0 {
            return Self(Some(layout.row));
        }
        let spans = &ruler.lines[index].spans;
        let text: String = spans.iter().map(|s| s.text.as_str()).collect();
        let mut cells = 0u32;
        for ch in text.chars().take(char_col as usize) {
            cells += CharCells::from(ch).0;
        }
        let seg = (cells / ruler.wrap_columns as u32).min(layout.rows.saturating_sub(1) as u32);
        Self(Some(layout.row + seg))
    }
}

pub(super) struct LineCharX(pub(super) f64);

impl From<(RowRuler<'_>, u32, u32)> for LineCharX {
    fn from((ruler, line_no, char_col): (RowRuler<'_>, u32, u32)) -> Self {
        if let Some(line) = ruler.lines.iter().find(|l| l.line_no == line_no) {
            let text: String = line.spans.iter().map(|s| s.text.as_str()).collect();
            return Self(CharColumnX::from((text.as_str(), ruler.metrics, char_col)).0);
        }
        Self(f64::from(char_col) * ruler.metrics.narrow)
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
        RowX::from((
            RowRuler {
                lines: &lines,
                layouts: &layouts,
                metrics: CellMetrics::MENLO,
                wrap_columns,
            },
            row,
            col,
        ))
        .0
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
        assert_eq!(usize::from(GutterWidth(0)), 3);
        assert_eq!(usize::from(GutterWidth(9)), 3);
        assert_eq!(usize::from(GutterWidth(1000)), 4);
        assert_eq!(usize::from(GutterWidth(99999)), 5);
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

        assert_eq!(u32::from(DisplayCells::from(text)), 9);

        let mut boundaries = vec![0];
        let mut cells = 0;
        for character in text.chars() {
            cells += CharCells::from(character).0;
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
        assert_eq!(u32::from(DisplayCells::from("今日の予定は？")), 14);
        assert_eq!(CellCharIndex::from(("今日の予定は？", 14)).0, 7);
        assert_eq!(CellCharIndex::from(("今日の予定は？", 4)).0, 2);
        assert_eq!(CellCharIndex::from(("ab今", 3)).0, 2);
        assert_eq!(CellCharIndex::from(("ab今", 4)).0, 3);
    }
}

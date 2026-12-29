use crate::rope::{LineCount, LineSlice, Rope};
use vmux_api::editor::{SelSpan, WordWrap};
use vmux_contract::event::FileLineLayout;

use crate::fold::FoldView;
use crate::text::DisplayCells;

pub struct WrapView {
    columns: u16,
    lines: Vec<FileLineLayout>,
    total_rows: u32,
}

impl WrapView {
    pub fn new(
        rope: &Rope,
        folds: &FoldView,
        mode: WordWrap,
        viewport_columns: u16,
        word_wrap_column: u16,
    ) -> Self {
        let columns = match mode {
            WordWrap::Off => 0,
            WordWrap::On => viewport_columns,
            WordWrap::WordWrapColumn => word_wrap_column.max(1),
            WordWrap::Bounded if viewport_columns == 0 => 0,
            WordWrap::Bounded => viewport_columns.min(word_wrap_column.max(1)),
        };
        let mut lines = Vec::new();
        let mut row = 0u32;
        for line_no in 0..LineCount::from(rope).0 as u32 {
            if folds.is_hidden(line_no) {
                continue;
            }
            let rows = if columns == 0 {
                1
            } else {
                let text: String = LineSlice::from((rope, line_no as usize))
                    .0
                    .into_iter()
                    .filter(|c| !matches!(c, '\n' | '\r'))
                    .collect();
                DisplayCells::from(text.as_str())
                    .width()
                    .max(1)
                    .div_ceil(columns as u32)
            }
            .min(u16::MAX as u32) as u16;
            lines.push(FileLineLayout { line_no, row, rows });
            row = row.saturating_add(rows as u32);
        }
        Self {
            columns,
            lines,
            total_rows: row.max(1),
        }
    }

    pub fn columns(&self) -> u16 {
        self.columns
    }

    pub fn total_rows(&self) -> u32 {
        self.total_rows
    }

    pub fn window(&self, first: u32, end: u32) -> Vec<FileLineLayout> {
        let start = self
            .lines
            .partition_point(|l| l.row + l.rows as u32 <= first);
        let end = self.lines.partition_point(|l| l.row < end);
        self.lines[start..end].to_vec()
    }

    pub fn line_at(&self, row: u32) -> Option<u32> {
        let i = self.lines.partition_point(|l| l.row + l.rows as u32 <= row);
        self.lines.get(i).map(|l| l.line_no)
    }

    pub fn position(&self, line_no: u32, column: u32) -> (u32, u32) {
        let Ok(index) = self.lines.binary_search_by_key(&line_no, |l| l.line_no) else {
            return (0, column);
        };
        let line = &self.lines[index];
        if self.columns == 0 {
            return (line.row, column);
        }
        let cols = self.columns as u32;
        if column > 0 && column >= (line.rows as u32).saturating_mul(cols) {
            return (line.row + (line.rows as u32).saturating_sub(1), cols);
        }
        (line.row + column / cols, column % cols)
    }

    pub fn selections(&self, selections: impl IntoIterator<Item = SelSpan>) -> Vec<SelSpan> {
        let mut out = Vec::new();
        for sel in selections {
            let Ok(index) = self.lines.binary_search_by_key(&sel.line, |l| l.line_no) else {
                continue;
            };
            let line = &self.lines[index];
            if self.columns == 0 {
                out.push(SelSpan {
                    row: line.row,
                    ..sel
                });
                continue;
            }
            let cols = self.columns as u32;
            let first = sel.start / cols;
            let last = match sel.end {
                u32::MAX => line.rows.saturating_sub(1) as u32,
                end if end > sel.start => end.saturating_sub(1) / cols,
                _ => first,
            };
            for seg in first..=last {
                let start = if seg == first { sel.start % cols } else { 0 };
                let end = match (sel.end == u32::MAX || seg < last, sel.end % cols) {
                    (true, _) => u32::MAX,
                    (false, 0) if sel.end > sel.start => cols,
                    (false, rem) => rem,
                };
                out.push(SelSpan {
                    line: sel.line,
                    row: line.row + seg,
                    start,
                    end,
                });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fold::FoldState;

    #[test]
    fn vscode_wrap_modes_resolve_columns() {
        let rope = Rope::from("x");
        let folds = FoldView::from((&FoldState::default(), 1));
        assert_eq!(
            WrapView::new(&rope, &folds, WordWrap::Off, 120, 80).columns(),
            0
        );
        assert_eq!(
            WrapView::new(&rope, &folds, WordWrap::On, 120, 80).columns(),
            120
        );
        assert_eq!(
            WrapView::new(&rope, &folds, WordWrap::WordWrapColumn, 120, 80).columns(),
            80
        );
        assert_eq!(
            WrapView::new(&rope, &folds, WordWrap::Bounded, 120, 80).columns(),
            80
        );
        assert_eq!(
            WrapView::new(&rope, &folds, WordWrap::Bounded, 60, 80).columns(),
            60
        );
    }

    #[test]
    fn wrapped_rows_drive_cursor_and_selection_geometry() {
        let rope = Rope::from("abcdefghijkl\nshort\n");
        let folds = FoldView::from((&FoldState::default(), LineCount::from(&rope).0 as u32));
        let view = WrapView::new(&rope, &folds, WordWrap::On, 5, 80);

        assert_eq!(view.total_rows(), 5);
        assert_eq!(view.position(0, 7), (1, 2));
        assert_eq!(view.position(1, 5), (3, 5));
        assert_eq!(view.line_at(0), Some(0));
        assert_eq!(view.line_at(2), Some(0));
        assert_eq!(view.line_at(3), Some(1));
        assert_eq!(view.line_at(99), None);
        assert_eq!(
            view.selections([SelSpan {
                line: 0,
                row: 0,
                start: 3,
                end: 11,
            }]),
            vec![
                SelSpan {
                    line: 0,
                    row: 0,
                    start: 3,
                    end: u32::MAX,
                },
                SelSpan {
                    line: 0,
                    row: 1,
                    start: 0,
                    end: u32::MAX,
                },
                SelSpan {
                    line: 0,
                    row: 2,
                    start: 0,
                    end: 1,
                },
            ]
        );
    }
}

use crate::rope::{LineCount, LineSlice, Rope};
use vmux_api::editor::{SelSpan, WordWrap};
use vmux_contract::event::FileLineLayout;

use crate::fold::{FoldView, LineHidden};
use crate::text::DisplayCells;

pub struct WrapView {
    pub columns: u16,
    lines: Vec<FileLineLayout>,
    pub total_rows: u32,
}

impl From<(&Rope, &FoldView, WordWrap, u16, u16)> for WrapView {
    fn from(
        (rope, folds, mode, viewport_columns, word_wrap_column): (
            &Rope,
            &FoldView,
            WordWrap,
            u16,
            u16,
        ),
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
            if LineHidden::from((folds, line_no)).0 {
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
                u32::from(DisplayCells::from(text.as_str()))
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
}

pub struct WrapWindow(pub Vec<FileLineLayout>);

impl From<(&WrapView, u32, u32)> for WrapWindow {
    fn from((view, first, end): (&WrapView, u32, u32)) -> Self {
        let start = view
            .lines
            .partition_point(|l| l.row + l.rows as u32 <= first);
        let end = view.lines.partition_point(|l| l.row < end);
        Self(view.lines[start..end].to_vec())
    }
}

pub struct WrapLineAt(pub Option<u32>);

impl From<(&WrapView, u32)> for WrapLineAt {
    fn from((view, row): (&WrapView, u32)) -> Self {
        let i = view.lines.partition_point(|l| l.row + l.rows as u32 <= row);
        Self(view.lines.get(i).map(|l| l.line_no))
    }
}

pub struct WrapPosition(pub u32, pub u32);

impl From<(&WrapView, u32, u32)> for WrapPosition {
    fn from((view, line_no, column): (&WrapView, u32, u32)) -> Self {
        let Ok(index) = view.lines.binary_search_by_key(&line_no, |l| l.line_no) else {
            return Self(0, column);
        };
        let line = &view.lines[index];
        if view.columns == 0 {
            return Self(line.row, column);
        }
        let cols = view.columns as u32;
        if column > 0 && column >= (line.rows as u32).saturating_mul(cols) {
            return Self(line.row + (line.rows as u32).saturating_sub(1), cols);
        }
        Self(line.row + column / cols, column % cols)
    }
}

pub struct WrapSelections(pub Vec<SelSpan>);

impl<I: IntoIterator<Item = SelSpan>> From<(&WrapView, I)> for WrapSelections {
    fn from((view, selections): (&WrapView, I)) -> Self {
        let mut out = Vec::new();
        for sel in selections {
            let Ok(index) = view.lines.binary_search_by_key(&sel.line, |l| l.line_no) else {
                continue;
            };
            let line = &view.lines[index];
            if view.columns == 0 {
                out.push(SelSpan {
                    row: line.row,
                    ..sel
                });
                continue;
            }
            let cols = view.columns as u32;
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
        Self(out)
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
            WrapView::from((&rope, &folds, WordWrap::Off, 120, 80)).columns,
            0
        );
        assert_eq!(
            WrapView::from((&rope, &folds, WordWrap::On, 120, 80)).columns,
            120
        );
        assert_eq!(
            WrapView::from((&rope, &folds, WordWrap::WordWrapColumn, 120, 80)).columns,
            80
        );
        assert_eq!(
            WrapView::from((&rope, &folds, WordWrap::Bounded, 120, 80)).columns,
            80
        );
        assert_eq!(
            WrapView::from((&rope, &folds, WordWrap::Bounded, 60, 80)).columns,
            60
        );
    }

    #[test]
    fn wrapped_rows_drive_cursor_and_selection_geometry() {
        let rope = Rope::from("abcdefghijkl\nshort\n");
        let folds = FoldView::from((&FoldState::default(), LineCount::from(&rope).0 as u32));
        let view = WrapView::from((&rope, &folds, WordWrap::On, 5, 80));

        assert_eq!(view.total_rows, 5);
        let WrapPosition(row, col) = WrapPosition::from((&view, 0, 7));
        assert_eq!((row, col), (1, 2));
        let WrapPosition(row, col) = WrapPosition::from((&view, 1, 5));
        assert_eq!((row, col), (3, 5));
        assert_eq!(WrapLineAt::from((&view, 0)).0, Some(0));
        assert_eq!(WrapLineAt::from((&view, 2)).0, Some(0));
        assert_eq!(WrapLineAt::from((&view, 3)).0, Some(1));
        assert_eq!(WrapLineAt::from((&view, 99)).0, None);
        assert_eq!(
            WrapSelections::from((
                &view,
                [SelSpan {
                    line: 0,
                    row: 0,
                    start: 3,
                    end: 11,
                }]
            ))
            .0,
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

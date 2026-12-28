use super::model::{BufferPoint, DisplayPoint, DisplayProjection, DisplayRow};

#[derive(Clone, Copy, Debug)]
pub struct DisplayPointOf<'a>(pub &'a DisplayProjection, pub BufferPoint);

#[derive(Clone, Copy, Debug)]
pub struct BufferPointOf<'a>(pub &'a DisplayProjection, pub DisplayPoint);

impl From<DisplayPointOf<'_>> for DisplayPoint {
    fn from(DisplayPointOf(projection, point): DisplayPointOf<'_>) -> Self {
        if projection.rows.is_empty() || projection.line_to_first_row.is_empty() {
            return Self { row: 0, col: 0 };
        }
        let last_line = projection.line_to_first_row.len().saturating_sub(1) as u32;
        let (line, target_col) = if point.line > last_line {
            (last_line, u32::MAX)
        } else {
            (point.line, point.col)
        };
        let Some(&first_row) = projection.line_to_first_row.get(line as usize) else {
            return Self { row: 0, col: 0 };
        };
        let first_idx = first_row as usize;
        let Some(&first_entry) = projection.rows.get(first_idx) else {
            return Self { row: 0, col: 0 };
        };
        let DisplayRow::Text {
            buffer_line,
            start_col,
            end_col,
            ..
        } = first_entry
        else {
            return Self {
                row: first_row,
                col: 0,
            };
        };
        if buffer_line != line {
            return Self {
                row: first_row,
                col: end_col.saturating_sub(start_col),
            };
        }
        let tail = &projection.rows[first_idx..];
        let chunk_count = tail.partition_point(|row| {
            matches!(row, DisplayRow::Text { buffer_line: row_line, .. } if *row_line == line)
        });
        if chunk_count == 0 {
            return Self {
                row: first_row,
                col: 0,
            };
        }
        let chunks = &tail[..chunk_count];
        let offset = chunks
            .partition_point(|row| {
                matches!(row, DisplayRow::Text { end_col: chunk_end, .. } if *chunk_end <= target_col)
            })
            .min(chunk_count.saturating_sub(1));
        match chunks.get(offset) {
            Some(DisplayRow::Text {
                start_col: chunk_start,
                end_col: chunk_end,
                ..
            }) => {
                let width = chunk_end.saturating_sub(*chunk_start);
                Self {
                    row: first_row.saturating_add(offset as u32),
                    col: target_col.saturating_sub(*chunk_start).min(width),
                }
            }
            _ => Self {
                row: first_row,
                col: 0,
            },
        }
    }
}

impl From<BufferPointOf<'_>> for Option<BufferPoint> {
    fn from(BufferPointOf(projection, point): BufferPointOf<'_>) -> Self {
        let row = projection.rows.get(point.row as usize)?;
        match *row {
            DisplayRow::Text {
                buffer_line,
                start_col,
                end_col,
                ..
            } => {
                let width = end_col.saturating_sub(start_col);
                Some(BufferPoint {
                    line: buffer_line,
                    col: start_col.saturating_add(point.col.min(width)),
                })
            }
            DisplayRow::InlineBlock { .. } => None,
        }
    }
}

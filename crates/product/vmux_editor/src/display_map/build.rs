use bevy_ecs::prelude::Entity;
use unicode_width::UnicodeWidthChar;

use crate::rope::{LineCount, LineSlice, Rope};

use super::model::{
    DisplayMapBuffer, DisplayProjection, DisplayRow, InlineBlockKind, InlineBlockPlacement,
    SoftWrapConfig,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FoldSpec {
    pub(super) start_line: u32,
    pub(super) end_line: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct BlockSpec {
    pub(super) entity: Entity,
    pub(super) anchor_line: u32,
    pub(super) height_rows: u32,
    pub(super) kind: InlineBlockKind,
    pub(super) placement: InlineBlockPlacement,
}

#[derive(Clone, Copy)]
struct MergedHiddenRanges;

#[derive(Clone, Copy)]
struct LineWrapRows;

#[derive(Clone, Copy)]
struct BlockRows;

#[derive(Clone, Copy)]
pub(super) struct ProjectionBuild;

impl From<(&[FoldSpec], u32, &mut Vec<(u32, u32)>)> for MergedHiddenRanges {
    fn from((folds, line_count, out): (&[FoldSpec], u32, &mut Vec<(u32, u32)>)) -> Self {
        out.clear();
        if line_count <= 1 || folds.is_empty() {
            return Self;
        }
        let last_line = line_count - 1;
        let mut raw: Vec<(u32, u32)> = Vec::with_capacity(folds.len());
        for fold in folds {
            if fold.start_line >= last_line || fold.end_line <= fold.start_line {
                continue;
            }
            let hidden_start = fold.start_line + 1;
            let hidden_end = fold.end_line.min(last_line);
            if hidden_start <= hidden_end {
                raw.push((hidden_start, hidden_end));
            }
        }
        raw.sort_unstable();
        for (start, end) in raw {
            match out.last_mut() {
                Some(last) if start <= last.1.saturating_add(1) => {
                    last.1 = last.1.max(end);
                }
                _ => out.push((start, end)),
            }
        }
        Self
    }
}

impl
    From<(
        &Rope,
        u32,
        SoftWrapConfig,
        Option<u32>,
        &mut Vec<DisplayRow>,
    )> for LineWrapRows
{
    fn from(
        (rope, line, config, folded_after, out): (
            &Rope,
            u32,
            SoftWrapConfig,
            Option<u32>,
            &mut Vec<DisplayRow>,
        ),
    ) -> Self {
        let tab_width = u32::from(config.tab_width.max(1));
        let max_columns = config.max_columns.filter(|&cols| cols > 0);
        let mut char_col = 0u32;
        let mut chunk_start = 0u32;
        let mut visual_col = 0u32;
        for ch in LineSlice::from((rope, line as usize)).0 {
            if ch == '\n' || ch == '\r' {
                continue;
            }
            let mut advance = if ch == '\t' {
                tab_width - (visual_col % tab_width)
            } else {
                UnicodeWidthChar::width(ch).unwrap_or(0) as u32
            };
            if let Some(limit) = max_columns
                && char_col > chunk_start
                && visual_col.saturating_add(advance) > limit
            {
                out.push(DisplayRow::Text {
                    buffer_line: line,
                    start_col: chunk_start,
                    end_col: char_col,
                    folded_after: None,
                });
                chunk_start = char_col;
                visual_col = 0;
                if ch == '\t' {
                    advance = tab_width;
                }
            }
            visual_col = visual_col.saturating_add(advance);
            char_col = char_col.saturating_add(1);
        }
        out.push(DisplayRow::Text {
            buffer_line: line,
            start_col: chunk_start,
            end_col: char_col,
            folded_after,
        });
        Self
    }
}

impl
    From<(
        &[BlockSpec],
        &mut usize,
        u32,
        InlineBlockPlacement,
        &mut Vec<DisplayRow>,
    )> for BlockRows
{
    fn from(
        (blocks, cursor, anchor_line, placement, out): (
            &[BlockSpec],
            &mut usize,
            u32,
            InlineBlockPlacement,
            &mut Vec<DisplayRow>,
        ),
    ) -> Self {
        while let Some(&block) = blocks.get(*cursor) {
            if block.anchor_line < anchor_line {
                *cursor += 1;
                continue;
            }
            if block.anchor_line > anchor_line || block.placement != placement {
                break;
            }
            for row_in_block in 0..block.height_rows {
                out.push(DisplayRow::InlineBlock {
                    block: block.entity,
                    anchor_line,
                    kind: block.kind,
                    row_in_block,
                });
            }
            *cursor += 1;
        }
        Self
    }
}

impl
    From<(
        &DisplayMapBuffer,
        SoftWrapConfig,
        &[FoldSpec],
        &mut [BlockSpec],
        &mut DisplayProjection,
    )> for ProjectionBuild
{
    fn from(
        (buffer, config, folds, blocks, projection): (
            &DisplayMapBuffer,
            SoftWrapConfig,
            &[FoldSpec],
            &mut [BlockSpec],
            &mut DisplayProjection,
        ),
    ) -> Self {
        let line_count = LineCount::from(&buffer.rope).0 as u32;
        let mut hidden: Vec<(u32, u32)> = Vec::new();
        let _ = MergedHiddenRanges::from((folds, line_count, &mut hidden));
        blocks.sort_unstable_by_key(|b| (b.anchor_line, b.placement, b.entity));
        projection.rows.clear();
        projection.line_to_first_row.clear();
        projection.line_to_first_row.resize(line_count as usize, 0);
        let mut hidden_idx = 0usize;
        let mut block_idx = 0usize;
        let mut line = 0u32;
        while line < line_count {
            let _ = BlockRows::from((
                &*blocks,
                &mut block_idx,
                line,
                InlineBlockPlacement::Above,
                &mut projection.rows,
            ));
            let first_row = projection.rows.len() as u32;
            projection.line_to_first_row[line as usize] = first_row;
            let fold_range = match hidden.get(hidden_idx) {
                Some(&(hidden_start, hidden_end)) if hidden_start == line.saturating_add(1) => {
                    hidden_idx += 1;
                    Some((hidden_start, hidden_end))
                }
                _ => None,
            };
            let folded_after = fold_range.map(|(_, hidden_end)| hidden_end - line);
            let _ = LineWrapRows::from((
                &buffer.rope,
                line,
                config,
                folded_after,
                &mut projection.rows,
            ));
            let last_row = projection.rows.len().saturating_sub(1) as u32;
            if let Some((hidden_start, hidden_end)) = fold_range {
                for hidden_line in hidden_start..=hidden_end {
                    projection.line_to_first_row[hidden_line as usize] = last_row;
                }
            }
            let _ = BlockRows::from((
                &*blocks,
                &mut block_idx,
                line,
                InlineBlockPlacement::Below,
                &mut projection.rows,
            ));
            line = match fold_range {
                Some((_, hidden_end)) => hidden_end.saturating_add(1),
                None => line.saturating_add(1),
            };
        }
        projection.total_rows = projection.rows.len() as u32;
        projection.projected_revision = buffer.revision;
        Self
    }
}

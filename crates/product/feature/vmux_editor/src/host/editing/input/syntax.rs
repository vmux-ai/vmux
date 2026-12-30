use std::iter::repeat_n;

use bevy_ecs::prelude::*;
use vmux_contract::event::{NoteBlock, NoteBlockKind};

use crate::edit::{EditCommand, Motion};
use crate::keymap::KeyInput;

#[derive(EntityEvent)]
pub(in crate::host::editing) struct KeyInputRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: uuid::Uuid,
    pub(in crate::host::editing) input: KeyInput,
}

#[derive(EntityEvent)]
pub(in crate::host::editing) struct ExInputRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: uuid::Uuid,
    pub(in crate::host::editing) line: String,
}

#[cfg(test)]
#[derive(EntityEvent)]
pub(in crate::host::editing) struct ParsedFixtureRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: uuid::Uuid,
    pub(in crate::host::editing) commands: Vec<EditCommand>,
}

pub(in crate::host::editing) struct CommandBatch;

impl From<(&mut Vec<EditCommand>, bool)> for CommandBatch {
    fn from((batch, repeat): (&mut Vec<EditCommand>, bool)) -> Self {
        if !repeat {
            return Self;
        }
        let mut commands = Vec::with_capacity(batch.len() * 2);
        for command in batch.drain(..) {
            if let EditCommand::ScrollViewport(lines) = command {
                commands.push(EditCommand::ScrollViewport(lines.saturating_mul(2)));
                continue;
            }
            let accelerate = matches!(
                &command,
                EditCommand::Move(
                    Motion::Left
                        | Motion::Right
                        | Motion::LeftBounded
                        | Motion::RightBounded
                        | Motion::Up
                        | Motion::Down,
                ) | EditCommand::Select(
                    Motion::Left
                        | Motion::Right
                        | Motion::LeftBounded
                        | Motion::RightBounded
                        | Motion::Up
                        | Motion::Down,
                )
            );
            if accelerate {
                commands.push(command.clone());
            }
            commands.push(command);
        }
        *batch = commands;
        Self
    }
}

impl From<(&mut Vec<EditCommand>, &[NoteBlock], u32)> for CommandBatch {
    fn from((batch, blocks, start_line): (&mut Vec<EditCommand>, &[NoteBlock], u32)) -> Self {
        let content_end = |block: &NoteBlock| {
            if matches!(block.block, NoteBlockKind::CodeBlock { .. }) {
                return block.end_line;
            }
            let line_count = block
                .source
                .trim_end_matches(['\r', '\n'])
                .lines()
                .count()
                .max(1) as u32;
            block
                .start_line
                .saturating_add(line_count)
                .min(block.end_line)
        };
        let mut line = start_line;
        let mut commands = Vec::new();
        for command in batch.drain(..) {
            let (direction, select) = match &command {
                EditCommand::Move(Motion::Down) => (1i8, false),
                EditCommand::Move(Motion::Up) => (-1i8, false),
                EditCommand::Select(Motion::Down) => (1i8, true),
                EditCommand::Select(Motion::Up) => (-1i8, true),
                _ => {
                    commands.push(command);
                    continue;
                }
            };
            let target = match if direction > 0 {
                Some(line.saturating_add(1))
            } else {
                line.checked_sub(1)
            } {
                None => Some(line),
                Some(adjacent)
                    if blocks.iter().any(|block| {
                        block.start_line <= adjacent && adjacent < content_end(block)
                    }) =>
                {
                    None
                }
                Some(_) if direction > 0 => blocks
                    .iter()
                    .find(|block| block.start_line > line)
                    .map(|block| block.start_line)
                    .or(Some(line)),
                Some(_) => blocks
                    .iter()
                    .rev()
                    .find(|block| content_end(block) <= line)
                    .map(|block| content_end(block).saturating_sub(1))
                    .or(Some(line)),
            };
            let Some(target) = target else {
                line = if direction > 0 {
                    line.saturating_add(1)
                } else {
                    line.saturating_sub(1)
                };
                commands.push(command);
                continue;
            };
            if target == line {
                continue;
            }
            let steps = target.abs_diff(line) as usize;
            line = target;
            let motion = if direction > 0 {
                Motion::Down
            } else {
                Motion::Up
            };
            let command = if select {
                EditCommand::Select(motion)
            } else {
                EditCommand::Move(motion)
            };
            commands.extend(repeat_n(command, steps));
        }
        *batch = commands;
        Self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::markdown::ParsedNote;

    fn move_steps(blocks: &[NoteBlock], line: u32, motion: Motion) -> usize {
        let mut batch = vec![EditCommand::Move(motion)];
        let _ = CommandBatch::from((&mut batch, blocks, line));
        batch.len()
    }

    #[test]
    fn blank_lines_between_paragraphs_are_skipped_by_vertical_motion() {
        let blocks = ParsedNote::parse("first\nline\n\nsecond\nline\n").blocks;
        assert_eq!(move_steps(&blocks, 1, Motion::Down), 2);
        assert_eq!(move_steps(&blocks, 3, Motion::Up), 2);
        assert_eq!(move_steps(&blocks, 0, Motion::Down), 1);
        assert_eq!(move_steps(&blocks, 4, Motion::Up), 1);
        assert_eq!(move_steps(&blocks, 0, Motion::Up), 0);
        assert_eq!(move_steps(&blocks, 4, Motion::Down), 0);
    }

    #[test]
    fn blank_lines_inside_fenced_code_block_step_one_line() {
        let blocks = ParsedNote::parse("```text\none\n\ntwo\n```\n\nafter\n").blocks;
        assert_eq!(move_steps(&blocks, 1, Motion::Down), 1);
        assert_eq!(move_steps(&blocks, 3, Motion::Up), 1);
    }

    #[test]
    fn paragraph_after_loose_list_tracks_list_content_end() {
        let blocks =
            ParsedNote::parse("- `vmux/` — references.\n\nThis structure is a starting point.\n")
                .blocks;
        assert_eq!(move_steps(&blocks, 0, Motion::Down), 2);
        assert_eq!(move_steps(&blocks, 2, Motion::Up), 2);
    }
}

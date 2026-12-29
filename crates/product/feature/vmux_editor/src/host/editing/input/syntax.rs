use std::iter::repeat_n;

use bevy_ecs::prelude::*;
use vmux_contract::event::NoteBlock;

use crate::edit::{EditCommand, Motion};
use crate::host::markdown::ParsedNote;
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
        let mut line = start_line;
        let mut commands = Vec::new();
        for command in batch.drain(..) {
            let (direction, select) = match &command {
                EditCommand::Move(Motion::Down) => (1, false),
                EditCommand::Move(Motion::Up) => (-1, false),
                EditCommand::Select(Motion::Down) => (1, true),
                EditCommand::Select(Motion::Up) => (-1, true),
                _ => {
                    commands.push(command);
                    continue;
                }
            };
            let Some(target) = ParsedNote::vertical_target(blocks, line, direction) else {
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

use crate::host::markdown::ParsedNote;
use bevy_ecs::prelude::*;
use vmux_api::editor::KeymapKind;
use vmux_ecs::event::NoteBlock;

use crate::edit::{EditCommand, EditMode, Motion};
use crate::keymap::{KeyInput, Keymap as _};

#[derive(EntityEvent)]
pub(in crate::host::editing) struct KeyInputRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: uuid::Uuid,
    pub(in crate::host::editing) input: KeyInput,
}

impl SyntaxInput for KeyInputRequest {
    const KEY: bool = true;

    fn document(&self) -> uuid::Uuid {
        self.document
    }

    fn parsed(
        &self,
        mode: EditMode,
        kind: KeymapKind,
        parser: &mut crate::keymap::vim::VimKeymap,
    ) -> (Vec<EditCommand>, EditMode) {
        match kind {
            KeymapKind::Vscode => (
                crate::keymap::vscode::VscodeKeymap.handle(&self.input),
                mode,
            ),
            KeymapKind::Vim => {
                let mut input = crate::keymap::vim::VimInput { parser, mode };
                let commands = input.handle(&self.input);
                (commands, input.mode())
            }
        }
    }
    fn accelerated(&self, decoded: Vec<EditCommand>) -> Vec<EditCommand> {
        if !self.input.repeat {
            return decoded;
        }
        let mut commands = Vec::with_capacity(decoded.len() * 2);
        for command in decoded {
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
        commands
    }

    fn remapped(
        &self,
        decoded: Vec<EditCommand>,
        blocks: &[NoteBlock],
        start_line: u32,
    ) -> Vec<EditCommand> {
        let mut line = start_line;
        let mut commands = Vec::new();
        for command in decoded {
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
            commands.extend(std::iter::repeat_n(command, steps));
        }
        commands
    }
}

#[derive(EntityEvent)]
pub(in crate::host::editing) struct ExInputRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: uuid::Uuid,
    pub(in crate::host::editing) line: String,
}

impl SyntaxInput for ExInputRequest {
    const KEY: bool = false;

    fn document(&self) -> uuid::Uuid {
        self.document
    }

    fn parsed(
        &self,
        mode: EditMode,
        _: KeymapKind,
        _: &mut crate::keymap::vim::VimKeymap,
    ) -> (Vec<EditCommand>, EditMode) {
        (
            crate::edit::ex::ExCommand::edits_from_line(&self.line),
            mode,
        )
    }
}

pub(in crate::host::editing) trait SyntaxInput: EntityEvent {
    const KEY: bool;
    fn document(&self) -> uuid::Uuid;
    fn accelerated(&self, commands: Vec<EditCommand>) -> Vec<EditCommand> {
        commands
    }
    fn remapped(&self, commands: Vec<EditCommand>, _: &[NoteBlock], _: u32) -> Vec<EditCommand> {
        commands
    }
    fn parsed(
        &self,
        mode: EditMode,
        kind: KeymapKind,
        parser: &mut crate::keymap::vim::VimKeymap,
    ) -> (Vec<EditCommand>, EditMode);
}

#[cfg(test)]
#[derive(EntityEvent)]
pub(in crate::host::editing) struct ParsedFixtureRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: uuid::Uuid,
    pub(in crate::host::editing) commands: Vec<EditCommand>,
}

#[cfg(test)]
impl SyntaxInput for ParsedFixtureRequest {
    const KEY: bool = false;

    fn document(&self) -> uuid::Uuid {
        self.document
    }

    fn parsed(
        &self,
        mode: EditMode,
        _: KeymapKind,
        _: &mut crate::keymap::vim::VimKeymap,
    ) -> (Vec<EditCommand>, EditMode) {
        (self.commands.clone(), mode)
    }
}

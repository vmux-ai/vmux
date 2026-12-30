use std::path::Path;
use std::process::Command;

use super::{ExternalOpenCommand, NativeVideoSupport, VimDesktopShortcut, VscodePlatformChord};
use crate::host::edit::command::{EditCommand, Motion, Operator, Target};
use crate::host::keymap::KeyInput;

impl From<&Path> for ExternalOpenCommand {
    fn from(path: &Path) -> Self {
        let mut command = Command::new("open");
        command.arg(path);
        Self(command)
    }
}

impl From<&str> for NativeVideoSupport {
    fn from(path: &str) -> Self {
        Self(
            Path::new(path)
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("mp4")
                        || ext.eq_ignore_ascii_case("m4v")
                        || ext.eq_ignore_ascii_case("mov")
                }),
        )
    }
}

impl From<&KeyInput> for VimDesktopShortcut {
    fn from(input: &KeyInput) -> Self {
        if !input.mods.meta || input.mods.ctrl || input.mods.alt {
            return Self(None);
        }
        let Some(command) = (match input.key.to_ascii_lowercase().as_str() {
            "c" => Some(EditCommand::Op {
                operator: Operator::Yank,
                target: Target::Selection,
                register: None,
            }),
            "x" => Some(EditCommand::Op {
                operator: Operator::Delete,
                target: Target::Selection,
                register: None,
            }),
            "v" => Some(EditCommand::Paste),
            "a" => Some(EditCommand::Move(Motion::DocStart)),
            "s" => Some(EditCommand::Save),
            "z" if input.mods.shift => Some(EditCommand::Redo),
            "z" => Some(EditCommand::Undo),
            "y" => Some(EditCommand::Redo),
            _ => None,
        }) else {
            return Self(None);
        };
        if input.key.eq_ignore_ascii_case("a") {
            Self(Some(vec![command, EditCommand::Select(Motion::DocEnd)]))
        } else {
            Self(Some(vec![command]))
        }
    }
}

impl From<&KeyInput> for VscodePlatformChord {
    fn from(input: &KeyInput) -> Self {
        let m = &input.mods;
        let sel = m.shift;
        if m.meta && !m.ctrl && !m.alt {
            let Some(motion) = (match input.key.as_str() {
                "ArrowLeft" => Some(Motion::LineStart),
                "ArrowRight" => Some(Motion::LineEnd),
                "ArrowUp" => Some(Motion::DocStart),
                "ArrowDown" => Some(Motion::DocEnd),
                _ => None,
            }) else {
                return Self(None);
            };
            return Self(Some(vec![if sel {
                EditCommand::Select(motion)
            } else {
                EditCommand::Move(motion)
            }]));
        }
        if m.ctrl && !m.meta && !m.alt {
            let Some(command) = (match input.key.as_str() {
                "a" | "A" => Some(if sel {
                    EditCommand::Select(Motion::LineStart)
                } else {
                    EditCommand::Move(Motion::LineStart)
                }),
                "e" | "E" => Some(if sel {
                    EditCommand::Select(Motion::LineEnd)
                } else {
                    EditCommand::Move(Motion::LineEnd)
                }),
                "f" | "F" => Some(if sel {
                    EditCommand::Select(Motion::Right)
                } else {
                    EditCommand::Move(Motion::Right)
                }),
                "b" | "B" => Some(if sel {
                    EditCommand::Select(Motion::Left)
                } else {
                    EditCommand::Move(Motion::Left)
                }),
                "n" | "N" => Some(if sel {
                    EditCommand::Select(Motion::Down)
                } else {
                    EditCommand::Move(Motion::Down)
                }),
                "p" | "P" => Some(if sel {
                    EditCommand::Select(Motion::Up)
                } else {
                    EditCommand::Move(Motion::Up)
                }),
                "d" | "D" => Some(EditCommand::DeleteForward),
                "h" | "H" => Some(EditCommand::DeleteBack),
                "k" | "K" => Some(EditCommand::Op {
                    operator: Operator::Delete,
                    target: Target::Motion(Motion::LineEnd, 1),
                    register: None,
                }),
                "w" | "W" => Some(EditCommand::DeleteWordBack),
                _ => None,
            }) else {
                return Self(None);
            };
            return Self(Some(vec![command]));
        }
        Self(None)
    }
}

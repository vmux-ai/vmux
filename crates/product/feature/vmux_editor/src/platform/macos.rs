use std::fs::{Metadata, OpenOptions};
use std::path::Path;
use std::process::{Command, Output};
use std::time::Duration;

use bevy_app::prelude::App;

use super::EditorPlatform;
use super::unix::Host as UnixHost;
use crate::host::edit::command::{EditCommand, Motion, Operator, Target};
use crate::host::keymap::{KeyInput, Mods};

pub(crate) struct Host;

impl EditorPlatform for Host {
    fn register_ui_pages(app: &mut App) {
        #[cfg(feature = "ui")]
        app.add_plugins((
            crate::ui::FilePage::plugin(),
            crate::ui::ProjectsPage::plugin(),
            crate::ui::PdfPage::plugin(),
            crate::ui::KnowledgePage::plugin(),
        ));
        #[cfg(not(feature = "ui"))]
        let _ = app;
    }

    fn apply_nonblock(options: &mut OpenOptions) {
        UnixHost::apply_nonblock(options);
    }

    fn same_file_entry(
        source: &Path,
        target: &Path,
        source_meta: &Metadata,
        target_meta: &Metadata,
    ) -> bool {
        UnixHost::same_file_entry(source, target, source_meta, target_meta)
    }

    fn run_linter_command(
        command: Command,
        timeout: Duration,
        max_output_bytes: usize,
    ) -> Option<Output> {
        UnixHost::run_linter_command(command, timeout, max_output_bytes)
    }

    fn open_external_command(path: &Path) -> Command {
        let mut command = Command::new("open");
        command.arg(path);
        command
    }

    fn supports_native_video(path: &str) -> bool {
        vmux_api::media::MediaKind::requires_native_video(path)
    }

    fn vim_desktop_shortcut(input: &KeyInput) -> Option<Vec<EditCommand>> {
        if !input.mods.meta || input.mods.ctrl || input.mods.alt {
            return None;
        }
        let command = match input.key.to_ascii_lowercase().as_str() {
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
        }?;
        if input.key.eq_ignore_ascii_case("a") {
            Some(vec![command, EditCommand::Select(Motion::DocEnd)])
        } else {
            Some(vec![command])
        }
    }

    fn vscode_gui_modifier(mods: &Mods) -> bool {
        mods.meta
    }

    fn vscode_platform_chord(input: &KeyInput) -> Option<Vec<EditCommand>> {
        let m = &input.mods;
        let sel = m.shift;
        if m.meta && !m.ctrl && !m.alt {
            let motion = match input.key.as_str() {
                "ArrowLeft" => Some(Motion::LineStart),
                "ArrowRight" => Some(Motion::LineEnd),
                "ArrowUp" => Some(Motion::DocStart),
                "ArrowDown" => Some(Motion::DocEnd),
                _ => None,
            }?;
            return Some(vec![if sel {
                EditCommand::Select(motion)
            } else {
                EditCommand::Move(motion)
            }]);
        }
        if m.ctrl && !m.meta && !m.alt {
            let command = match input.key.as_str() {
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
            }?;
            return Some(vec![command]);
        }
        None
    }
}

use std::fs::{Metadata, OpenOptions};
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use bevy_app::prelude::App;

use super::EditorPlatform;
use crate::host::edit::command::{EditCommand, Motion};
use crate::host::keymap::{KeyInput, Mods};

pub(crate) struct Host;

impl EditorPlatform for Host {
    fn register_ui_pages(_app: &mut App) {}

    fn apply_nonblock(_options: &mut OpenOptions) {}

    fn same_file_entry(
        source: &Path,
        target: &Path,
        _source_meta: &Metadata,
        _target_meta: &Metadata,
    ) -> bool {
        source.canonicalize().ok() == target.canonicalize().ok()
    }

    fn run_linter_command(
        mut command: Command,
        _timeout: Duration,
        _max_output_bytes: usize,
    ) -> Option<Output> {
        command.stdin(Stdio::null()).output().ok()
    }

    fn open_external_command(path: &Path) -> Command {
        let mut command = Command::new("rundll32.exe");
        command.arg("url.dll,FileProtocolHandler").arg(path);
        command
    }

    fn supports_native_video(_path: &str) -> bool {
        false
    }

    fn vim_desktop_shortcut(_input: &KeyInput) -> Option<Vec<EditCommand>> {
        None
    }

    fn vscode_gui_modifier(mods: &Mods) -> bool {
        mods.meta || mods.ctrl
    }

    fn vscode_platform_chord(input: &KeyInput) -> Option<Vec<EditCommand>> {
        if input.mods.ctrl && !input.mods.alt && !input.mods.meta {
            let command = match input.key.as_str() {
                "Home" if input.mods.shift => Some(EditCommand::Select(Motion::DocStart)),
                "Home" => Some(EditCommand::Move(Motion::DocStart)),
                "End" if input.mods.shift => Some(EditCommand::Select(Motion::DocEnd)),
                "End" => Some(EditCommand::Move(Motion::DocEnd)),
                _ => None,
            }?;
            return Some(vec![command]);
        }
        None
    }
}

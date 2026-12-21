use std::fs::{Metadata, OpenOptions};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::process::{Command, Output};
use std::time::Duration;

use bevy_app::prelude::App;
use vmux_job::process::{BoundedOutput, BoundedProcess};

use super::EditorPlatform;
use crate::host::edit::command::{EditCommand, Motion};
use crate::host::keymap::{KeyInput, Mods};

pub(crate) struct Host;

impl EditorPlatform for Host {
    fn register_ui_pages(_app: &mut App) {}

    fn apply_nonblock(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NONBLOCK);
    }

    fn same_file_entry(
        _source: &Path,
        _target: &Path,
        source_meta: &Metadata,
        target_meta: &Metadata,
    ) -> bool {
        source_meta.dev() == target_meta.dev() && source_meta.ino() == target_meta.ino()
    }

    fn run_linter_command(
        command: Command,
        timeout: Duration,
        max_output_bytes: usize,
    ) -> Option<Output> {
        BoundedProcess::run_output(command, timeout, max_output_bytes)
            .ok()
            .map(BoundedOutput::into_std_output)
    }

    fn open_external_command(path: &Path) -> Command {
        let mut command = Command::new("xdg-open");
        command.arg(path);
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

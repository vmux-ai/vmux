use std::fs::{Metadata, OpenOptions};
use std::path::Path;
use std::process::{Command, Output};
use std::time::Duration;

use bevy_app::prelude::App;

use crate::host::edit::command::EditCommand;
use crate::host::keymap::{KeyInput, Mods};

#[cfg(not(any(unix, target_os = "windows")))]
pub(crate) use fallback::Host;
#[cfg(target_os = "macos")]
pub(crate) use macos::Host;
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) use unix::Host;
#[cfg(target_os = "windows")]
pub(crate) use windows::Host;

#[cfg(not(any(unix, target_os = "windows")))]
mod fallback;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(unix)]
mod unix;
#[cfg(target_os = "windows")]
mod windows;

pub(crate) trait EditorPlatform {
    fn register_ui_pages(app: &mut App);

    fn apply_nonblock(options: &mut OpenOptions);

    fn same_file_entry(
        source: &Path,
        target: &Path,
        source_meta: &Metadata,
        target_meta: &Metadata,
    ) -> bool;

    fn run_linter_command(
        command: Command,
        timeout: Duration,
        max_output_bytes: usize,
    ) -> Option<Output>;

    fn open_external_command(path: &Path) -> Command;

    fn supports_native_video(path: &str) -> bool;

    fn vim_desktop_shortcut(input: &KeyInput) -> Option<Vec<EditCommand>>;

    fn vscode_gui_modifier(mods: &Mods) -> bool;

    fn vscode_platform_chord(input: &KeyInput) -> Option<Vec<EditCommand>>;
}

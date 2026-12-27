use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt;
#[cfg(not(target_os = "macos"))]
use std::path::Path;
#[cfg(not(target_os = "macos"))]
use std::process::Command;

use bevy_app::{App, Plugin};
use vmux_lsp::LspEnvConfig;

use super::NonblockOpenOptions;
#[cfg(not(target_os = "macos"))]
use super::{ExternalOpenCommand, NativeVideoSupport, VimDesktopShortcut, VscodePlatformChord};
#[cfg(not(target_os = "macos"))]
use crate::host::edit::command::{EditCommand, Motion};
#[cfg(not(target_os = "macos"))]
use crate::host::keymap::KeyInput;

pub(crate) struct PlatformEditorPlugin;

impl Plugin for PlatformEditorPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<LspEnvConfig>() {
            app.insert_resource(LspEnvConfig::default());
        }
    }
}

impl From<&mut OpenOptions> for NonblockOpenOptions {
    fn from(options: &mut OpenOptions) -> Self {
        options.custom_flags(libc::O_NONBLOCK);
        Self(())
    }
}

#[cfg(not(target_os = "macos"))]
impl From<&Path> for ExternalOpenCommand {
    fn from(path: &Path) -> Self {
        let mut command = Command::new("xdg-open");
        command.arg(path);
        Self(command)
    }
}

#[cfg(not(target_os = "macos"))]
impl From<&str> for NativeVideoSupport {
    fn from(_path: &str) -> Self {
        Self(false)
    }
}

#[cfg(not(target_os = "macos"))]
impl From<&KeyInput> for VimDesktopShortcut {
    fn from(_input: &KeyInput) -> Self {
        Self(None)
    }
}

#[cfg(not(target_os = "macos"))]
impl From<&KeyInput> for VscodePlatformChord {
    fn from(input: &KeyInput) -> Self {
        if input.mods.ctrl && !input.mods.alt && !input.mods.meta {
            let command = match input.key.as_str() {
                "Home" if input.mods.shift => Some(EditCommand::Select(Motion::DocStart)),
                "Home" => Some(EditCommand::Move(Motion::DocStart)),
                "End" if input.mods.shift => Some(EditCommand::Select(Motion::DocEnd)),
                "End" => Some(EditCommand::Move(Motion::DocEnd)),
                _ => None,
            };
            return Self(command.map(|cmd| vec![cmd]));
        }
        Self(None)
    }
}

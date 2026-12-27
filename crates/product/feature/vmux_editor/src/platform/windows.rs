use std::fs::OpenOptions;
use std::path::Path;
use std::process::Command;

use bevy_app::{App, Plugin};
use vmux_lsp::LspEnvConfig;

use super::{
    ExternalOpenCommand, NativeVideoSupport, NonblockOpenOptions, VimDesktopShortcut,
    VscodePlatformChord,
};
use crate::host::edit::command::{EditCommand, Motion};
use crate::host::keymap::KeyInput;

pub(crate) struct PlatformEditorPlugin;

impl Plugin for PlatformEditorPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<LspEnvConfig>() {
            app.insert_resource(LspEnvConfig {
                pathext: std::env::var("PATHEXT").ok(),
            });
        }
    }
}

impl From<&mut OpenOptions> for NonblockOpenOptions {
    fn from(_options: &mut OpenOptions) -> Self {
        Self(())
    }
}

impl From<&Path> for ExternalOpenCommand {
    fn from(path: &Path) -> Self {
        let mut command = Command::new("rundll32.exe");
        command.arg("url.dll,FileProtocolHandler").arg(path);
        Self(command)
    }
}

impl From<&str> for NativeVideoSupport {
    fn from(_path: &str) -> Self {
        Self(false)
    }
}

impl From<&KeyInput> for VimDesktopShortcut {
    fn from(_input: &KeyInput) -> Self {
        Self(None)
    }
}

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

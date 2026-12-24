use std::ffi::OsStr;
use std::fs::{Metadata, OpenOptions};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use super::{EditorEnvConfig, EditorPlatform};
use crate::host::edit::command::{EditCommand, Motion};
use crate::host::keymap::{KeyInput, Mods};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub(crate) struct Host;

impl EditorPlatform for Host {
    fn read_env_config() -> EditorEnvConfig {
        EditorEnvConfig {
            pathext: std::env::var("PATHEXT").ok(),
        }
    }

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
        command
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .output()
            .ok()
    }

    fn prepare_lsp_command(
        program: &str,
        args: &[String],
        path_env: &OsStr,
        env: &EditorEnvConfig,
    ) -> Command {
        let pathext_raw = env.pathext.as_deref().unwrap_or(".EXE;.CMD;.BAT;.COM");
        let mut extensions: Vec<String> = pathext_raw
            .split(';')
            .map(str::trim)
            .filter(|ext| !ext.is_empty())
            .map(|ext| {
                if ext.starts_with('.') {
                    ext.to_ascii_uppercase()
                } else {
                    format!(".{}", ext.to_ascii_uppercase())
                }
            })
            .collect();
        if extensions.is_empty() {
            extensions = [".EXE", ".CMD", ".BAT", ".COM"]
                .into_iter()
                .map(str::to_string)
                .collect();
        }
        let base = program.rsplit(['/', '\\']).next().unwrap_or(program);
        let has_known_ext = base.rsplit_once('.').is_some_and(|(_, ext)| {
            extensions.iter().any(|known| {
                known
                    .strip_prefix('.')
                    .is_some_and(|suffix| suffix.eq_ignore_ascii_case(ext))
            })
        });
        let candidates: Vec<String> = if has_known_ext {
            vec![program.to_string()]
        } else {
            extensions
                .iter()
                .map(|ext| format!("{program}{ext}"))
                .collect()
        };
        let mut resolved = PathBuf::from(program);
        if program.contains(['/', '\\']) {
            if let Some(found) = candidates.iter().map(PathBuf::from).find(|p| p.is_file()) {
                resolved = found;
            }
        } else {
            'search: for dir in std::env::split_paths(path_env) {
                for candidate in &candidates {
                    let path = dir.join(candidate);
                    if path.is_file() {
                        resolved = path;
                        break 'search;
                    }
                }
            }
        }
        let is_batch = resolved
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"));
        let mut command = if is_batch {
            let mut parts = Vec::with_capacity(args.len() + 1);
            parts.push(format!("\"{}\"", resolved.to_string_lossy()));
            for arg in args {
                if arg.is_empty() {
                    parts.push("\"\"".to_string());
                } else if arg.bytes().any(|b| {
                    matches!(
                        b,
                        b' ' | b'\t'
                            | b'"'
                            | b'&'
                            | b'|'
                            | b'<'
                            | b'>'
                            | b'('
                            | b')'
                            | b'^'
                            | b'%'
                            | b'!'
                            | b'='
                            | b';'
                            | b','
                    )
                }) {
                    let escaped = arg.replace('"', "\\\"").replace('%', "\"^%\"");
                    parts.push(format!("\"{escaped}\""));
                } else {
                    parts.push(arg.clone());
                }
            }
            let mut cmd = Command::new("cmd.exe");
            cmd.args(["/d", "/s", "/c"])
                .raw_arg(format!("\"{}\"", parts.join(" ")));
            cmd
        } else {
            let mut cmd = Command::new(&resolved);
            cmd.args(args);
            cmd
        };
        command.creation_flags(CREATE_NO_WINDOW);
        command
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

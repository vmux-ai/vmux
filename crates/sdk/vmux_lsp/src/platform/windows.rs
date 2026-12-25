use std::ffi::OsStr;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use super::{LspEnvConfig, LspPlatform};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub(crate) struct Host;

impl LspPlatform for Host {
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
        env: &LspEnvConfig,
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
}

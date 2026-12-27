use std::env;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use super::{LinterOutput, LinterRunSpec, LspServerCommand, LspServerCommandSpec};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CMD_META_CHARS: &[u8] = b" \t\"&|<>()^%!=;,";

impl From<LinterRunSpec> for LinterOutput {
    fn from(mut spec: LinterRunSpec) -> Self {
        Self(
            spec.command
                .creation_flags(CREATE_NO_WINDOW)
                .stdin(Stdio::null())
                .output()
                .ok(),
        )
    }
}

impl From<LspServerCommandSpec<'_>> for LspServerCommand {
    fn from(spec: LspServerCommandSpec<'_>) -> Self {
        let pathext_raw = spec.env.pathext.as_deref().unwrap_or(".EXE;.CMD;.BAT;.COM");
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
        let base = spec
            .program
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(spec.program);
        let has_known_ext = base.rsplit_once('.').is_some_and(|(_, ext)| {
            extensions.iter().any(|known| {
                known
                    .strip_prefix('.')
                    .is_some_and(|suffix| suffix.eq_ignore_ascii_case(ext))
            })
        });
        let candidates: Vec<String> = if has_known_ext {
            vec![spec.program.to_string()]
        } else {
            extensions
                .iter()
                .map(|ext| format!("{}{ext}", spec.program))
                .collect()
        };
        let mut resolved = PathBuf::from(spec.program);
        if spec.program.contains(['/', '\\']) {
            if let Some(found) = candidates.iter().map(PathBuf::from).find(|p| p.is_file()) {
                resolved = found;
            }
        } else {
            'search: for dir in env::split_paths(spec.path_env) {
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
            let mut parts = Vec::with_capacity(spec.args.len() + 1);
            parts.push(format!("\"{}\"", resolved.to_string_lossy()));
            for arg in spec.args {
                if arg.is_empty() {
                    parts.push("\"\"".to_string());
                } else if arg.bytes().any(|b| CMD_META_CHARS.contains(&b)) {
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
            cmd.args(spec.args);
            cmd
        };
        command.creation_flags(CREATE_NO_WINDOW);
        Self(command)
    }
}

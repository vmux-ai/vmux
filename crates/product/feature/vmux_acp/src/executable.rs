use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};

use vmux_path::DirectoryEntries;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathExtList(Vec<String>);

impl Default for PathExtList {
    fn default() -> Self {
        Self::from(Self::DEFAULT)
    }
}

impl From<&str> for PathExtList {
    fn from(raw: &str) -> Self {
        let mut extensions = Vec::new();
        for segment in raw.split(';') {
            let trimmed = segment.trim();
            if trimmed.is_empty() {
                continue;
            }
            let normalized = if trimmed.starts_with('.') {
                trimmed.to_ascii_uppercase()
            } else {
                format!(".{}", trimmed.to_ascii_uppercase())
            };
            if normalized.len() > 1 && !extensions.contains(&normalized) {
                extensions.push(normalized);
            }
        }
        if extensions.is_empty() {
            return Self(
                Self::DEFAULT_EXTENSIONS
                    .iter()
                    .map(|ext| (*ext).to_string())
                    .collect(),
            );
        }
        Self(extensions)
    }
}

impl From<Option<&str>> for PathExtList {
    fn from(value: Option<&str>) -> Self {
        value.map(Self::from).unwrap_or_default()
    }
}

impl PathExtList {
    pub const DEFAULT: &'static str = ".EXE;.CMD;.BAT;.COM";
    const DEFAULT_EXTENSIONS: &'static [&'static str] = &[".EXE", ".CMD", ".BAT", ".COM"];
}

struct DirectoryExecutableFiles(Vec<(String, PathBuf)>);

impl From<&Path> for DirectoryExecutableFiles {
    fn from(dir: &Path) -> Self {
        let Ok(DirectoryEntries(read_dir)) = DirectoryEntries::try_from(dir) else {
            return Self(Vec::new());
        };
        let mut files = Vec::new();
        for entry in read_dir.flatten() {
            let path = entry.path();
            if path.is_file()
                && let Some(name) = entry.file_name().to_str()
            {
                files.push((name.to_string(), path));
            }
        }
        Self(files)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowsExecutableLookup {
    pub command: String,
    pub path_env: String,
    pub pathext: PathExtList,
}

impl From<&WindowsExecutableLookup> for Option<PathBuf> {
    fn from(lookup: &WindowsExecutableLookup) -> Self {
        if lookup.command.is_empty() {
            return None;
        }
        let basename = lookup
            .command
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(&lookup.command);
        let has_known_extension = basename
            .trim_end_matches([' ', '.'])
            .rsplit_once('.')
            .is_some_and(|(_, ext)| {
                lookup.pathext.0.iter().any(|candidate| {
                    candidate
                        .strip_prefix('.')
                        .is_some_and(|known| known.eq_ignore_ascii_case(ext))
                })
            });
        let mut names = Vec::with_capacity(lookup.pathext.0.len() + 1);
        if has_known_extension {
            names.push(lookup.command.clone());
        } else {
            if basename.contains('.') {
                names.push(lookup.command.clone());
            }
            for extension in &lookup.pathext.0 {
                names.push(format!("{}{extension}", lookup.command));
            }
        }
        if lookup.command.contains(['/', '\\']) {
            for candidate in &names {
                let path = Path::new(candidate);
                if let (Some(parent), Some(file_name)) =
                    (path.parent(), path.file_name().and_then(|n| n.to_str()))
                    && let Some(found) = DirectoryExecutableFiles::from(parent)
                        .0
                        .iter()
                        .find(|(name, _)| name.eq_ignore_ascii_case(file_name))
                        .map(|(_, path)| path.clone())
                {
                    return Some(found);
                }
                if path.is_file() {
                    return Some(path.to_path_buf());
                }
            }
            return None;
        }
        for entry in lookup.path_env.split(';') {
            let trimmed = entry.trim();
            let unquoted = trimmed
                .strip_prefix('"')
                .and_then(|rest| rest.strip_suffix('"'))
                .unwrap_or(trimmed)
                .trim();
            if unquoted.is_empty() {
                continue;
            }
            let dir = PathBuf::from(unquoted);
            let files = DirectoryExecutableFiles::from(dir.as_path());
            for candidate in &names {
                if let Some(found) = files
                    .0
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case(candidate))
                    .map(|(_, path)| path.clone())
                {
                    return Some(found);
                }
                let exact = dir.join(candidate);
                if exact.is_file() {
                    return Some(exact);
                }
            }
        }
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowsInvocationError {
    ControlCharacter,
}

impl fmt::Display for WindowsInvocationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ControlCharacter => {
                f.write_str("Windows batch invocation rejects NUL, CR, and LF characters")
            }
        }
    }
}

impl Error for WindowsInvocationError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowsCommandSpec {
    pub program: String,
    pub args: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowsInvocation {
    pub program: String,
    pub args: Vec<String>,
    pub raw_cmd_line: Option<String>,
    pub uses_cmd_wrapper: bool,
}

impl TryFrom<WindowsCommandSpec> for WindowsInvocation {
    type Error = WindowsInvocationError;

    fn try_from(spec: WindowsCommandSpec) -> Result<Self, Self::Error> {
        let basename = spec
            .program
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(&spec.program);
        let is_batch_wrapper = basename
            .trim_end_matches([' ', '.'])
            .rsplit_once('.')
            .is_some_and(|(_, extension)| {
                extension.eq_ignore_ascii_case("cmd") || extension.eq_ignore_ascii_case("bat")
            });
        if !is_batch_wrapper {
            return Ok(Self {
                program: spec.program,
                args: spec.args,
                raw_cmd_line: None,
                uses_cmd_wrapper: false,
            });
        }
        let mut parts = Vec::with_capacity(spec.args.len() + 1);
        for (index, arg) in [&spec.program].into_iter().chain(&spec.args).enumerate() {
            if arg.bytes().any(|b| b"\0\r\n".contains(&b)) {
                return Err(WindowsInvocationError::ControlCharacter);
            }
            let quoted = if arg.is_empty() {
                "\"\"".to_string()
            } else if !arg.bytes().any(|b| b" \t\"&|<>()^%!=;,".contains(&b)) {
                arg.clone()
            } else {
                let mut out = String::with_capacity(arg.len() + 4);
                out.push('"');
                let mut backslashes = 0usize;
                for ch in arg.chars() {
                    match ch {
                        '\\' => backslashes += 1,
                        '"' => {
                            for _ in 0..(backslashes * 2 + 1) {
                                out.push('\\');
                            }
                            out.push('"');
                            backslashes = 0;
                        }
                        '%' => {
                            for _ in 0..backslashes {
                                out.push('\\');
                            }
                            backslashes = 0;
                            out.push_str("\"^%\"");
                        }
                        other => {
                            for _ in 0..backslashes {
                                out.push('\\');
                            }
                            backslashes = 0;
                            out.push(other);
                        }
                    }
                }
                for _ in 0..(backslashes * 2) {
                    out.push('\\');
                }
                out.push('"');
                out
            };
            if index == 0 && !quoted.starts_with('"') {
                parts.push(format!("\"{quoted}\""));
            } else {
                parts.push(quoted);
            }
        }
        let cmd_line = format!("\"{}\"", parts.join(" "));
        Ok(Self {
            program: "cmd.exe".to_string(),
            args: vec![
                "/d".to_string(),
                "/s".to_string(),
                "/c".to_string(),
                cmd_line.clone(),
            ],
            raw_cmd_line: Some(cmd_line),
            uses_cmd_wrapper: true,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn pathext_parses_defaults_deduplicates_and_normalizes_order() {
        assert_eq!(PathExtList::default().0, &[".EXE", ".CMD", ".BAT", ".COM"]);
        assert_eq!(
            PathExtList::from(" .cmd ; exe ; ; .CMD ; bat ; . ").0,
            &[".CMD", ".EXE", ".BAT"]
        );
        assert_eq!(
            PathExtList::from(";;;").0,
            &[".EXE", ".CMD", ".BAT", ".COM"]
        );
        assert_eq!(PathExtList::from(None).0, &[".EXE", ".CMD", ".BAT", ".COM"]);
    }

    #[test]
    fn resolve_respects_existing_extensions_non_pathext_dots_and_quoted_path_dirs() {
        let temp = tempfile::tempdir().unwrap();
        let dir1 = temp.path().join("Program Files");
        let dir2 = temp.path().join("npm");
        fs::create_dir_all(&dir1).unwrap();
        fs::create_dir_all(&dir2).unwrap();

        let claude_exe = dir1.join("claude.exe");
        let claude_exe_exe = dir1.join("claude.exe.EXE");
        fs::write(&claude_exe, b"exe").unwrap();
        fs::write(&claude_exe_exe, b"double").unwrap();

        let tool_exact = dir2.join("tool.v2");
        let tool_cmd = dir2.join("tool.v2.CMD");
        fs::write(&tool_exact, b"exact").unwrap();
        fs::write(&tool_cmd, b"cmd").unwrap();

        let path_env = format!(" \"{}\" ;; {} ; ", dir1.display(), dir2.display());

        assert_eq!(
            Option::<PathBuf>::from(&WindowsExecutableLookup {
                command: "claude.exe".into(),
                path_env: path_env.clone(),
                pathext: PathExtList::default(),
            })
            .unwrap(),
            claude_exe
        );
        assert_eq!(
            Option::<PathBuf>::from(&WindowsExecutableLookup {
                command: claude_exe.to_string_lossy().into_owned(),
                path_env: String::new(),
                pathext: PathExtList::default(),
            })
            .unwrap(),
            claude_exe
        );
        assert_eq!(
            Option::<PathBuf>::from(&WindowsExecutableLookup {
                command: "tool.v2".into(),
                path_env: path_env.clone(),
                pathext: PathExtList::default(),
            })
            .unwrap(),
            tool_exact
        );
        fs::remove_file(&tool_exact).unwrap();
        assert_eq!(
            Option::<PathBuf>::from(&WindowsExecutableLookup {
                command: "tool.v2".into(),
                path_env: path_env.clone(),
                pathext: PathExtList::default(),
            })
            .unwrap(),
            tool_cmd
        );
        assert_eq!(
            Option::<PathBuf>::from(&WindowsExecutableLookup {
                command: String::new(),
                path_env,
                pathext: PathExtList::default(),
            }),
            None
        );
    }

    #[test]
    fn resolve_honors_pathext_priority_and_path_directory_order() {
        let temp = tempfile::tempdir().unwrap();
        let dir1 = temp.path().join("first");
        let dir2 = temp.path().join("second");
        fs::create_dir_all(&dir1).unwrap();
        fs::create_dir_all(&dir2).unwrap();

        let claude_exe = dir1.join("claude.exe");
        let claude_cmd = dir1.join("claude.cmd");
        fs::write(&claude_exe, b"exe").unwrap();
        fs::write(&claude_cmd, b"cmd").unwrap();

        let npx_cmd = dir1.join("npx.cmd");
        let npx_bat = dir1.join("npx.bat");
        fs::write(&npx_cmd, b"cmd").unwrap();
        fs::write(&npx_bat, b"bat").unwrap();

        let vibe_cmd = dir1.join("vibe.cmd");
        let vibe_exe = dir2.join("vibe.exe");
        fs::write(&vibe_cmd, b"cmd").unwrap();
        fs::write(&vibe_exe, b"exe").unwrap();

        let path_env = format!("\"{}\";{}", dir1.display(), dir2.display());

        let resolved_claude = Option::<PathBuf>::from(&WindowsExecutableLookup {
            command: "claude".into(),
            path_env: path_env.clone(),
            pathext: PathExtList::default(),
        })
        .unwrap();
        assert_eq!(resolved_claude, claude_exe);

        let resolved_npx = Option::<PathBuf>::from(&WindowsExecutableLookup {
            command: "npx".into(),
            path_env: path_env.clone(),
            pathext: PathExtList::default(),
        })
        .unwrap();
        assert_eq!(resolved_npx, npx_cmd);

        let resolved_vibe = Option::<PathBuf>::from(&WindowsExecutableLookup {
            command: "vibe".into(),
            path_env: path_env.clone(),
            pathext: PathExtList::default(),
        })
        .unwrap();
        assert_eq!(resolved_vibe, vibe_cmd);

        let custom_order = Option::<PathBuf>::from(&WindowsExecutableLookup {
            command: "claude".into(),
            path_env,
            pathext: PathExtList::from(".CMD;.EXE"),
        })
        .unwrap();
        assert_eq!(custom_order, claude_cmd);
    }

    #[test]
    fn batch_wrapper_detection_and_quoting_handle_spaces_metacharacters_and_control_chars() {
        for wrapped_program in ["npx.cmd", r"C:\Program Files\nodejs\npx.CMD", "tool.bat."] {
            let plan = WindowsInvocation::try_from(WindowsCommandSpec {
                program: wrapped_program.to_string(),
                args: Vec::new(),
            })
            .unwrap();
            assert!(plan.uses_cmd_wrapper);
        }
        for direct_program in ["claude.exe", "vibe"] {
            let plan = WindowsInvocation::try_from(WindowsCommandSpec {
                program: direct_program.to_string(),
                args: Vec::new(),
            })
            .unwrap();
            assert!(!plan.uses_cmd_wrapper);
        }

        let direct = WindowsInvocation::try_from(WindowsCommandSpec {
            program: r"C:\tools\claude.exe".to_string(),
            args: vec!["--acp".to_string(), "hello world".to_string()],
        })
        .unwrap();
        assert!(!direct.uses_cmd_wrapper);
        assert_eq!(direct.program, r"C:\tools\claude.exe");
        assert_eq!(direct.raw_cmd_line, None);

        let wrapped = WindowsInvocation::try_from(WindowsCommandSpec {
            program: r"C:\Program Files\nodejs\npx.cmd".to_string(),
            args: vec![
                "--yes".to_string(),
                "@agentclientprotocol/claude-agent-acp".to_string(),
                "a & b".to_string(),
                r#"say "hi""#.to_string(),
                "100%TEMP%".to_string(),
                String::new(),
            ],
        })
        .unwrap();
        assert!(wrapped.uses_cmd_wrapper);
        assert_eq!(wrapped.program, "cmd.exe");
        assert_eq!(&wrapped.args[..3], &["/d", "/s", "/c"]);
        let raw = wrapped.raw_cmd_line.as_deref().unwrap();
        assert!(raw.starts_with("\"\"C:\\Program Files\\nodejs\\npx.cmd\" "));
        assert!(raw.contains("--yes @agentclientprotocol/claude-agent-acp"));
        assert!(raw.contains("\"a & b\""));
        assert!(raw.contains(r#""say \"hi\"""#));
        assert!(raw.contains("\"100\"^%\"TEMP\"^%\"\""));
        assert!(raw.ends_with(" \"\"\""));

        for bad in ["bad\nline", "bad\rline", "bad\0nul"] {
            assert_eq!(
                WindowsInvocation::try_from(WindowsCommandSpec {
                    program: "npx.cmd".to_string(),
                    args: vec![bad.to_string()],
                }),
                Err(WindowsInvocationError::ControlCharacter)
            );
        }
    }
}

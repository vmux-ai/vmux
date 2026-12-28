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

impl PathExtList {
    pub const DEFAULT: &'static str = ".EXE;.CMD;.BAT;.COM";
    const DEFAULT_EXTENSIONS: &'static [&'static str] = &[".EXE", ".CMD", ".BAT", ".COM"];

    pub fn from_env_value(value: Option<&str>) -> Self {
        value.map(Self::from).unwrap_or_default()
    }

    pub fn extensions(&self) -> &[String] {
        &self.0
    }

    pub fn has_known_extension(&self, name: &str) -> bool {
        let trimmed = name.trim_end_matches([' ', '.']);
        let Some((_, ext)) = trimmed.rsplit_once('.') else {
            return false;
        };
        self.0.iter().any(|candidate| {
            candidate
                .strip_prefix('.')
                .is_some_and(|known| known.eq_ignore_ascii_case(ext))
        })
    }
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

impl DirectoryExecutableFiles {
    fn find(&self, target: &str) -> Option<PathBuf> {
        self.0
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(target))
            .map(|(_, path)| path.clone())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowsExecutableLookup {
    pub command: String,
    pub path_env: String,
    pub pathext: PathExtList,
}

impl WindowsExecutableLookup {
    pub fn new(
        command: impl Into<String>,
        path_env: impl Into<String>,
        pathext: PathExtList,
    ) -> Self {
        Self {
            command: command.into(),
            path_env: path_env.into(),
            pathext,
        }
    }

    pub fn candidate_names(&self) -> Vec<String> {
        if self.command.is_empty() {
            return Vec::new();
        }
        let basename = self
            .command
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(&self.command);
        if self.pathext.has_known_extension(basename) {
            return vec![self.command.clone()];
        }
        let mut names = Vec::with_capacity(self.pathext.extensions().len() + 1);
        if basename.contains('.') {
            names.push(self.command.clone());
        }
        for extension in self.pathext.extensions() {
            names.push(format!("{}{extension}", self.command));
        }
        names
    }

    pub fn path_dirs(&self) -> Vec<PathBuf> {
        let mut dirs = Vec::new();
        for entry in self.path_env.split(';') {
            let trimmed = entry.trim();
            let unquoted = trimmed
                .strip_prefix('"')
                .and_then(|rest| rest.strip_suffix('"'))
                .unwrap_or(trimmed)
                .trim();
            if !unquoted.is_empty() {
                dirs.push(PathBuf::from(unquoted));
            }
        }
        dirs
    }

    pub fn candidate_paths(&self) -> Vec<PathBuf> {
        let names = self.candidate_names();
        if self.command.contains(['/', '\\']) {
            return names.into_iter().map(PathBuf::from).collect();
        }
        let mut paths = Vec::new();
        for dir in self.path_dirs() {
            for name in &names {
                paths.push(dir.join(name));
            }
        }
        paths
    }

    pub fn resolve(&self) -> Option<PathBuf> {
        let names = self.candidate_names();
        if names.is_empty() {
            return None;
        }
        if self.command.contains(['/', '\\']) {
            for candidate in &names {
                let path = Path::new(candidate);
                if let (Some(parent), Some(file_name)) =
                    (path.parent(), path.file_name().and_then(|n| n.to_str()))
                    && let Some(found) = DirectoryExecutableFiles::from(parent).find(file_name)
                {
                    return Some(found);
                }
                if path.is_file() {
                    return Some(path.to_path_buf());
                }
            }
            return None;
        }
        for dir in self.path_dirs() {
            let files = DirectoryExecutableFiles::from(dir.as_path());
            for candidate in &names {
                if let Some(found) = files.find(candidate) {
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

impl std::error::Error for WindowsInvocationError {}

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
        if !Self::is_batch_wrapper(&spec.program) {
            return Ok(Self {
                program: spec.program,
                args: spec.args,
                raw_cmd_line: None,
                uses_cmd_wrapper: false,
            });
        }
        let mut parts = Vec::with_capacity(spec.args.len() + 1);
        let program_token = Self::quote_batch_arg(&spec.program)?;
        if program_token.starts_with('"') {
            parts.push(program_token);
        } else {
            parts.push(format!("\"{program_token}\""));
        }
        for arg in &spec.args {
            parts.push(Self::quote_batch_arg(arg)?);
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

impl WindowsInvocation {
    pub fn is_batch_wrapper(program: &str) -> bool {
        let basename = program.rsplit(['/', '\\']).next().unwrap_or(program);
        let trimmed = basename.trim_end_matches([' ', '.']);
        let Some((_, extension)) = trimmed.rsplit_once('.') else {
            return false;
        };
        extension.eq_ignore_ascii_case("cmd") || extension.eq_ignore_ascii_case("bat")
    }

    pub fn quote_batch_arg(arg: &str) -> Result<String, WindowsInvocationError> {
        if arg.bytes().any(|b| matches!(b, b'\0' | b'\r' | b'\n')) {
            return Err(WindowsInvocationError::ControlCharacter);
        }
        if arg.is_empty() {
            return Ok("\"\"".to_string());
        }
        let needs_quoting = arg.bytes().any(|b| {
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
        });
        if !needs_quoting {
            return Ok(arg.to_string());
        }
        let mut out = String::with_capacity(arg.len() + 4);
        out.push('"');
        let mut backslashes = 0usize;
        for ch in arg.chars() {
            match ch {
                '\\' => {
                    backslashes += 1;
                }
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
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn pathext_parses_defaults_deduplicates_and_normalizes_order() {
        assert_eq!(
            PathExtList::default().extensions(),
            &[".EXE", ".CMD", ".BAT", ".COM"]
        );
        assert_eq!(
            PathExtList::from(" .cmd ; exe ; ; .CMD ; bat ; . ").extensions(),
            &[".CMD", ".EXE", ".BAT"]
        );
        assert_eq!(
            PathExtList::from(";;;").extensions(),
            &[".EXE", ".CMD", ".BAT", ".COM"]
        );
        assert_eq!(
            PathExtList::from_env_value(None).extensions(),
            &[".EXE", ".CMD", ".BAT", ".COM"]
        );
    }

    #[test]
    fn candidate_ordering_respects_pathext_and_existing_extensions() {
        for agent in ["claude", "codex", "gemini", "vibe", "npx"] {
            let lookup = WindowsExecutableLookup::new(agent, r"C:\bin", PathExtList::default());
            assert_eq!(
                lookup.candidate_names(),
                vec![
                    format!("{agent}.EXE"),
                    format!("{agent}.CMD"),
                    format!("{agent}.BAT"),
                    format!("{agent}.COM"),
                ]
            );
        }

        let already_exe =
            WindowsExecutableLookup::new("claude.exe", r"C:\bin", PathExtList::default());
        assert_eq!(already_exe.candidate_names(), vec!["claude.exe"]);

        let already_cmd =
            WindowsExecutableLookup::new(r"C:\npm\npx.cmd", r"C:\bin", PathExtList::default());
        assert_eq!(already_cmd.candidate_names(), vec![r"C:\npm\npx.cmd"]);

        let non_pathext_dot =
            WindowsExecutableLookup::new("tool.v2", r"C:\bin", PathExtList::default());
        assert_eq!(
            non_pathext_dot.candidate_names(),
            vec![
                "tool.v2",
                "tool.v2.EXE",
                "tool.v2.CMD",
                "tool.v2.BAT",
                "tool.v2.COM",
            ]
        );
    }

    #[test]
    fn path_dirs_strip_quotes_and_skip_empty_segments() {
        let lookup = WindowsExecutableLookup::new(
            "npx",
            r#" "C:\Program Files\nodejs" ;; C:\Users\dev\AppData\Roaming\npm ; "#,
            PathExtList::default(),
        );
        assert_eq!(
            lookup.path_dirs(),
            vec![
                PathBuf::from(r"C:\Program Files\nodejs"),
                PathBuf::from(r"C:\Users\dev\AppData\Roaming\npm"),
            ]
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

        let resolved_claude =
            WindowsExecutableLookup::new("claude", &path_env, PathExtList::default())
                .resolve()
                .unwrap();
        assert_eq!(resolved_claude, claude_exe);

        let resolved_npx = WindowsExecutableLookup::new("npx", &path_env, PathExtList::default())
            .resolve()
            .unwrap();
        assert_eq!(resolved_npx, npx_cmd);

        let resolved_vibe = WindowsExecutableLookup::new("vibe", &path_env, PathExtList::default())
            .resolve()
            .unwrap();
        assert_eq!(resolved_vibe, vibe_cmd);

        let custom_order =
            WindowsExecutableLookup::new("claude", &path_env, PathExtList::from(".CMD;.EXE"))
                .resolve()
                .unwrap();
        assert_eq!(custom_order, claude_cmd);
    }

    #[test]
    fn batch_wrapper_detection_and_quoting_handle_spaces_metacharacters_and_control_chars() {
        assert!(WindowsInvocation::is_batch_wrapper("npx.cmd"));
        assert!(WindowsInvocation::is_batch_wrapper(
            r"C:\Program Files\nodejs\npx.CMD"
        ));
        assert!(WindowsInvocation::is_batch_wrapper("tool.bat."));
        assert!(!WindowsInvocation::is_batch_wrapper("claude.exe"));
        assert!(!WindowsInvocation::is_batch_wrapper("vibe"));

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

        assert_eq!(
            WindowsInvocation::quote_batch_arg("bad\nline"),
            Err(WindowsInvocationError::ControlCharacter)
        );
        assert_eq!(
            WindowsInvocation::quote_batch_arg("bad\rline"),
            Err(WindowsInvocationError::ControlCharacter)
        );
        assert_eq!(
            WindowsInvocation::quote_batch_arg("bad\0nul"),
            Err(WindowsInvocationError::ControlCharacter)
        );
    }
}

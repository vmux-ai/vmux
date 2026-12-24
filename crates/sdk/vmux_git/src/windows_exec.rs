use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
pub const LOCKFILE_EXCLUSIVE_LOCK: u32 = 0x0000_0002;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowsGitPathExt(Vec<String>);

impl Default for WindowsGitPathExt {
    fn default() -> Self {
        Self::from(Self::DEFAULT)
    }
}

impl From<&str> for WindowsGitPathExt {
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

impl WindowsGitPathExt {
    pub const DEFAULT: &'static str = ".EXE;.CMD;.BAT;.COM";
    const DEFAULT_EXTENSIONS: &'static [&'static str] = &[".EXE", ".CMD", ".BAT", ".COM"];

    pub fn from_env(value: Option<&str>) -> Self {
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

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowsGitInstallRoots {
    pub program_files: Option<String>,
    pub program_files_x86: Option<String>,
    pub local_app_data: Option<String>,
    pub user_profile: Option<String>,
}

#[derive(Default)]
struct WindowsGitProcessEnv {
    path: String,
    pathext: Option<String>,
    roots: WindowsGitInstallRoots,
}

struct ProcessWindowsGitEnv;

impl From<ProcessWindowsGitEnv> for WindowsGitProcessEnv {
    fn from(_: ProcessWindowsGitEnv) -> Self {
        let mut env = Self::default();
        for (key, value) in std::env::vars() {
            if key.eq_ignore_ascii_case("PATH") {
                env.path = value;
            } else if key.eq_ignore_ascii_case("PATHEXT") {
                env.pathext = Some(value);
            } else if key.eq_ignore_ascii_case("ProgramFiles") {
                env.roots.program_files = Some(value);
            } else if key.eq_ignore_ascii_case("ProgramFiles(x86)") {
                env.roots.program_files_x86 = Some(value);
            } else if key.eq_ignore_ascii_case("LOCALAPPDATA") {
                env.roots.local_app_data = Some(value);
            } else if key.eq_ignore_ascii_case("USERPROFILE") {
                env.roots.user_profile = Some(value);
            }
        }
        env
    }
}

impl WindowsGitInstallRoots {
    pub fn from_env() -> Self {
        WindowsGitProcessEnv::from(ProcessWindowsGitEnv).roots
    }

    pub fn candidates_for(&self, tool: &str) -> Vec<PathBuf> {
        let tool = tool.trim();
        let mut candidates = Vec::new();
        let git_match = tool.eq_ignore_ascii_case("git") || tool.eq_ignore_ascii_case("git.exe");
        let gh_match = tool.eq_ignore_ascii_case("gh") || tool.eq_ignore_ascii_case("gh.exe");
        if git_match {
            for root in [
                self.program_files.as_deref(),
                self.program_files_x86.as_deref(),
            ] {
                if let Some(base) = root.map(str::trim).filter(|r| !r.is_empty()) {
                    Self::push_joined(&mut candidates, base, &["Git", "cmd", "git.exe"]);
                    Self::push_joined(&mut candidates, base, &["Git", "bin", "git.exe"]);
                }
            }
            if let Some(base) = self
                .local_app_data
                .as_deref()
                .map(str::trim)
                .filter(|r| !r.is_empty())
            {
                Self::push_joined(
                    &mut candidates,
                    base,
                    &["Programs", "Git", "cmd", "git.exe"],
                );
                Self::push_joined(
                    &mut candidates,
                    base,
                    &["Programs", "Git", "bin", "git.exe"],
                );
            }
            if let Some(base) = self
                .user_profile
                .as_deref()
                .map(str::trim)
                .filter(|r| !r.is_empty())
            {
                Self::push_joined(&mut candidates, base, &["scoop", "shims", "git.exe"]);
            }
        } else if gh_match {
            for root in [
                self.program_files.as_deref(),
                self.program_files_x86.as_deref(),
                self.local_app_data.as_deref(),
            ] {
                if let Some(base) = root.map(str::trim).filter(|r| !r.is_empty()) {
                    Self::push_joined(&mut candidates, base, &["GitHub CLI", "gh.exe"]);
                }
            }
            if let Some(base) = self
                .user_profile
                .as_deref()
                .map(str::trim)
                .filter(|r| !r.is_empty())
            {
                Self::push_joined(&mut candidates, base, &["scoop", "shims", "gh.exe"]);
            }
        }
        candidates
    }

    pub(crate) fn join_root(root: &str, segments: &[&str]) -> PathBuf {
        let uses_windows_sep = root.contains('\\')
            || (root.len() >= 2
                && root.as_bytes()[0].is_ascii_alphabetic()
                && root.as_bytes()[1] == b':');
        if uses_windows_sep {
            let mut out = root.trim_end_matches(['\\', '/']).to_string();
            for segment in segments {
                out.push('\\');
                out.push_str(segment);
            }
            return PathBuf::from(out);
        }
        let mut path = PathBuf::from(root);
        for segment in segments {
            path.push(segment);
        }
        path
    }

    fn push_joined(list: &mut Vec<PathBuf>, root: &str, segments: &[&str]) {
        let candidate = Self::join_root(root, segments);
        if !list.iter().any(|existing| existing == &candidate) {
            list.push(candidate);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowsGitToolLookup {
    pub tool: String,
    pub path_env: String,
    pub pathext: WindowsGitPathExt,
    pub roots: WindowsGitInstallRoots,
}

impl WindowsGitToolLookup {
    pub fn for_tool(
        tool: impl Into<String>,
        path_env: impl Into<String>,
        pathext: WindowsGitPathExt,
    ) -> Self {
        Self {
            tool: tool.into(),
            path_env: path_env.into(),
            pathext,
            roots: WindowsGitInstallRoots::default(),
        }
    }

    pub fn from_env(tool: &str) -> Self {
        let env = WindowsGitProcessEnv::from(ProcessWindowsGitEnv);
        Self {
            tool: tool.to_string(),
            path_env: env.path,
            pathext: WindowsGitPathExt::from_env(env.pathext.as_deref()),
            roots: env.roots,
        }
    }

    pub fn with_install_roots(mut self, roots: WindowsGitInstallRoots) -> Self {
        self.roots = roots;
        self
    }

    pub fn candidate_names(&self) -> Vec<String> {
        let tool = self.tool.trim();
        if tool.is_empty() {
            return Vec::new();
        }
        let basename = tool.rsplit(['/', '\\']).next().unwrap_or(tool);
        if self.pathext.has_known_extension(basename) {
            return vec![tool.to_string()];
        }
        let mut names = Vec::with_capacity(self.pathext.extensions().len() + 1);
        if basename.contains('.') {
            names.push(tool.to_string());
        }
        for extension in self.pathext.extensions() {
            names.push(format!("{tool}{extension}"));
        }
        names
    }

    pub fn path_dirs(&self) -> Vec<String> {
        let mut dirs = Vec::new();
        for entry in self.path_env.split(';') {
            let trimmed = entry.trim();
            let unquoted = trimmed
                .strip_prefix('"')
                .and_then(|rest| rest.strip_suffix('"'))
                .unwrap_or(trimmed)
                .trim();
            if !unquoted.is_empty() {
                dirs.push(unquoted.to_string());
            }
        }
        dirs
    }

    pub fn candidate_paths(&self) -> Vec<PathBuf> {
        let names = self.candidate_names();
        let mut paths = Vec::new();
        if self.tool.contains(['/', '\\']) {
            for name in names {
                let candidate = PathBuf::from(name);
                if !paths.contains(&candidate) {
                    paths.push(candidate);
                }
            }
            return paths;
        }
        for dir in self.path_dirs() {
            for name in &names {
                let candidate = WindowsGitInstallRoots::join_root(&dir, &[name.as_str()]);
                if !paths.contains(&candidate) {
                    paths.push(candidate);
                }
            }
        }
        for fallback in self.roots.candidates_for(&self.tool) {
            if !paths.contains(&fallback) {
                paths.push(fallback);
            }
        }
        paths
    }

    pub fn resolve_with(&self, mut probe: impl FnMut(&Path) -> Option<PathBuf>) -> Option<PathBuf> {
        for candidate in self.candidate_paths() {
            if let Some(found) = probe(&candidate) {
                return Some(found);
            }
        }
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WindowsGitPath(String);

impl From<&str> for WindowsGitPath {
    fn from(raw: &str) -> Self {
        let replaced = raw.replace('\\', "/");
        let stripped = if let Some(rest) = replaced
            .get(..8)
            .filter(|prefix| prefix.eq_ignore_ascii_case("//?/UNC/"))
            .and_then(|_| replaced.get(8..))
        {
            format!("//{rest}")
        } else if let Some(rest) = replaced.strip_prefix("//?/") {
            rest.to_string()
        } else {
            replaced
        };
        let is_unc = stripped.starts_with("//");
        let body = stripped.strip_prefix("//").unwrap_or(stripped.as_str());
        let mut normalized = String::with_capacity(stripped.len());
        if is_unc {
            normalized.push_str("//");
        }
        let mut prev_slash = false;
        for ch in body.chars() {
            if ch == '/' {
                if !prev_slash {
                    normalized.push('/');
                    prev_slash = true;
                }
            } else {
                normalized.push(ch);
                prev_slash = false;
            }
        }
        while normalized.len() > 1 && normalized.ends_with('/') {
            let is_drive_root = normalized.len() == 3
                && normalized.as_bytes()[0].is_ascii_alphabetic()
                && normalized.as_bytes()[1] == b':';
            if is_drive_root {
                break;
            }
            normalized.pop();
        }
        Self(normalized)
    }
}

impl From<&Path> for WindowsGitPath {
    fn from(path: &Path) -> Self {
        Self::from(path.to_string_lossy().as_ref())
    }
}

impl From<WindowsGitPath> for Vec<u8> {
    fn from(path: WindowsGitPath) -> Self {
        path.0.into_bytes()
    }
}

impl WindowsGitPath {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn index_path_spec(&self) -> OsString {
        OsString::from(format!(":{}", self.0))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowsWidePath(pub Vec<u16>);

impl From<&Path> for WindowsWidePath {
    fn from(path: &Path) -> Self {
        let text = path.to_string_lossy();
        let mut wide: Vec<u16> = text.encode_utf16().filter(|&unit| unit != 0).collect();
        wide.push(0);
        Self(wide)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pathext_normalizes_case_deduplicates_and_falls_back_to_defaults() {
        let parsed = WindowsGitPathExt::from("exe; .cmd ; .EXE ; bat");
        assert_eq!(parsed.extensions(), &[".EXE", ".CMD", ".BAT"]);
        assert!(parsed.has_known_extension("git.exe"));
        assert!(parsed.has_known_extension("GH.CMD"));
        assert!(!parsed.has_known_extension("git"));
        assert!(!parsed.has_known_extension("git.rs"));

        let fallback = WindowsGitPathExt::from_env(Some(" ;  ; "));
        assert_eq!(fallback.extensions(), &[".EXE", ".CMD", ".BAT", ".COM"]);
    }

    #[test]
    fn lookup_generates_standard_git_and_gh_candidates_with_pathext_precedence() {
        let roots = WindowsGitInstallRoots {
            program_files: Some(r"C:\Program Files".into()),
            program_files_x86: Some(r"C:\Program Files (x86)".into()),
            local_app_data: Some(r"C:\Users\alice\AppData\Local".into()),
            user_profile: Some(r"C:\Users\alice".into()),
        };
        let git_lookup = WindowsGitToolLookup::for_tool(
            "git",
            r#""C:\Tools\Bin"; C:\Custom\Git\cmd"#,
            WindowsGitPathExt::default(),
        )
        .with_install_roots(roots.clone());
        let paths = git_lookup.candidate_paths();
        assert_eq!(paths[0], PathBuf::from(r"C:\Tools\Bin\git.EXE"));
        assert_eq!(paths[1], PathBuf::from(r"C:\Tools\Bin\git.CMD"));
        assert!(paths.contains(&PathBuf::from(r"C:\Program Files\Git\cmd\git.exe")));
        assert!(paths.contains(&PathBuf::from(r"C:\Program Files\Git\bin\git.exe")));
        assert!(paths.contains(&PathBuf::from(r"C:\Program Files (x86)\Git\cmd\git.exe")));
        assert!(paths.contains(&PathBuf::from(
            r"C:\Users\alice\AppData\Local\Programs\Git\cmd\git.exe"
        )));
        assert!(paths.contains(&PathBuf::from(r"C:\Users\alice\scoop\shims\git.exe")));

        let gh_candidates = WindowsGitInstallRoots {
            program_files_x86: None,
            ..roots
        }
        .candidates_for("gh");
        assert_eq!(
            gh_candidates,
            vec![
                PathBuf::from(r"C:\Program Files\GitHub CLI\gh.exe"),
                PathBuf::from(r"C:\Users\alice\AppData\Local\GitHub CLI\gh.exe"),
                PathBuf::from(r"C:\Users\alice\scoop\shims\gh.exe"),
            ]
        );
    }

    #[test]
    fn lookup_resolves_from_path_then_falls_back_to_program_files_install() {
        let probe = |candidate: &Path| {
            if let (Some(parent), Some(target)) = (
                candidate.parent(),
                candidate.file_name().and_then(|v| v.to_str()),
            ) && let Ok(entries) = std::fs::read_dir(parent)
            {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_file()
                        && entry
                            .file_name()
                            .to_str()
                            .is_some_and(|name| name.eq_ignore_ascii_case(target))
                    {
                        return Some(path);
                    }
                }
            }
            candidate.is_file().then(|| candidate.to_path_buf())
        };
        let root = std::env::temp_dir().join(format!("vmx972-git-lookup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let bin_dir = root.join("path-bin");
        let pf_dir = root.join("ProgramFiles");
        let git_cmd_dir = pf_dir.join("Git").join("cmd");
        std::fs::create_dir_all(&bin_dir).unwrap();
        std::fs::create_dir_all(&git_cmd_dir).unwrap();

        let fallback_git = git_cmd_dir.join("git.exe");
        std::fs::write(&fallback_git, b"stub-git").unwrap();

        let fallback_lookup = WindowsGitToolLookup::for_tool(
            "git",
            bin_dir.to_string_lossy().as_ref(),
            WindowsGitPathExt::default(),
        )
        .with_install_roots(WindowsGitInstallRoots {
            program_files: Some(pf_dir.to_string_lossy().into_owned()),
            ..WindowsGitInstallRoots::default()
        });
        assert_eq!(fallback_lookup.resolve_with(probe), Some(fallback_git));

        let cmd_git = bin_dir.join("git.cmd");
        let exe_git = bin_dir.join("git.exe");
        std::fs::write(&cmd_git, b"cmd").unwrap();
        assert_eq!(fallback_lookup.resolve_with(probe), Some(cmd_git));

        std::fs::write(&exe_git, b"exe").unwrap();
        assert_eq!(fallback_lookup.resolve_with(probe), Some(exe_git));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn windows_git_path_normalizes_separators_extended_prefixes_and_index_specs() {
        let rel = WindowsGitPath::from(r"src\core\command.rs");
        assert_eq!(rel.as_str(), "src/core/command.rs");
        assert_eq!(Vec::<u8>::from(rel.clone()), b"src/core/command.rs");
        assert_eq!(
            rel.index_path_spec(),
            OsString::from(":src/core/command.rs")
        );

        let extended = WindowsGitPath::from(r"\\?\C:\Users\alice\repo\\src\lib.rs");
        assert_eq!(extended.as_str(), "C:/Users/alice/repo/src/lib.rs");

        let unc = WindowsGitPath::from(r"\\?\UNC\server\share\project\file.rs");
        assert_eq!(unc.as_str(), "//server/share/project/file.rs");

        let drive_root = WindowsGitPath::from(r"C:\");
        assert_eq!(drive_root.as_str(), "C:/");

        let wide = WindowsWidePath::from(Path::new(r"C:\repo\git.exe")).0;
        assert_eq!(wide.last().copied(), Some(0));
        assert_eq!(
            String::from_utf16(&wide[..wide.len() - 1]).unwrap(),
            r"C:\repo\git.exe"
        );
    }
}

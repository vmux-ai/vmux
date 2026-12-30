use std::env;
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

impl From<Option<&str>> for WindowsGitPathExt {
    fn from(value: Option<&str>) -> Self {
        value.map(Self::from).unwrap_or_default()
    }
}

impl AsRef<[String]> for WindowsGitPathExt {
    fn as_ref(&self) -> &[String] {
        &self.0
    }
}

impl WindowsGitPathExt {
    pub const DEFAULT: &'static str = ".EXE;.CMD;.BAT;.COM";
    const DEFAULT_EXTENSIONS: &'static [&'static str] = &[".EXE", ".CMD", ".BAT", ".COM"];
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
        for (key, value) in env::vars() {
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowsGitToolLookup {
    pub tool: String,
    pub path_env: String,
    pub pathext: WindowsGitPathExt,
    pub roots: WindowsGitInstallRoots,
}

impl From<&WindowsGitToolLookup> for Vec<PathBuf> {
    fn from(lookup: &WindowsGitToolLookup) -> Self {
        let tool = lookup.tool.trim();
        if tool.is_empty() {
            return Self::new();
        }
        let basename = tool.rsplit(['/', '\\']).next().unwrap_or(tool);
        let known_ext = basename
            .trim_end_matches([' ', '.'])
            .rsplit_once('.')
            .is_some_and(|(_, ext)| {
                lookup.pathext.0.iter().any(|c| {
                    c.strip_prefix('.')
                        .is_some_and(|k| k.eq_ignore_ascii_case(ext))
                })
            });
        let names = if known_ext {
            vec![tool.to_string()]
        } else {
            let mut names = Vec::with_capacity(lookup.pathext.0.len() + 1);
            if basename.contains('.') {
                names.push(tool.to_string());
            }
            names.extend(lookup.pathext.0.iter().map(|ext| format!("{tool}{ext}")));
            names
        };
        let mut paths = Self::new();
        if lookup.tool.contains(['/', '\\']) {
            for name in names {
                let candidate = PathBuf::from(name);
                if !paths.contains(&candidate) {
                    paths.push(candidate);
                }
            }
            return paths;
        }
        let mut push_joined = |root: &str, segments: &[&str]| {
            let win_sep = root.contains('\\')
                || root
                    .as_bytes()
                    .get(..2)
                    .is_some_and(|b| b[0].is_ascii_alphabetic() && b[1] == b':');
            let candidate = if win_sep {
                let base = root.trim_end_matches(['\\', '/']);
                PathBuf::from(format!("{base}\\{}", segments.join("\\")))
            } else {
                let mut path = PathBuf::from(root);
                path.extend(segments);
                path
            };
            if !paths.contains(&candidate) {
                paths.push(candidate);
            }
        };
        for entry in lookup.path_env.split(';') {
            let trimmed = entry.trim();
            let dir = trimmed
                .strip_prefix('"')
                .and_then(|rest| rest.strip_suffix('"'))
                .unwrap_or(trimmed)
                .trim();
            if !dir.is_empty() {
                for name in &names {
                    push_joined(dir, &[name.as_str()]);
                }
            }
        }
        let r = &lookup.roots;
        let (pf, pf86) = (r.program_files.as_deref(), r.program_files_x86.as_deref());
        let (local, home) = (r.local_app_data.as_deref(), r.user_profile.as_deref());
        let specs: &[(Option<&str>, &[&str])] =
            if tool.eq_ignore_ascii_case("git") || tool.eq_ignore_ascii_case("git.exe") {
                &[
                    (pf, &["Git", "cmd", "git.exe"]),
                    (pf, &["Git", "bin", "git.exe"]),
                    (pf86, &["Git", "cmd", "git.exe"]),
                    (pf86, &["Git", "bin", "git.exe"]),
                    (local, &["Programs", "Git", "cmd", "git.exe"]),
                    (local, &["Programs", "Git", "bin", "git.exe"]),
                    (home, &["scoop", "shims", "git.exe"]),
                ]
            } else if tool.eq_ignore_ascii_case("gh") || tool.eq_ignore_ascii_case("gh.exe") {
                &[
                    (pf, &["GitHub CLI", "gh.exe"]),
                    (pf86, &["GitHub CLI", "gh.exe"]),
                    (local, &["GitHub CLI", "gh.exe"]),
                    (home, &["scoop", "shims", "gh.exe"]),
                ]
            } else {
                &[]
            };
        for &(root, segments) in specs {
            if let Some(base) = root.map(str::trim).filter(|r| !r.is_empty()) {
                push_joined(base, segments);
            }
        }
        paths
    }
}

impl From<&str> for WindowsGitToolLookup {
    fn from(tool: &str) -> Self {
        let env = WindowsGitProcessEnv::from(ProcessWindowsGitEnv);
        Self {
            tool: tool.to_string(),
            path_env: env.path,
            pathext: WindowsGitPathExt::from(env.pathext.as_deref()),
            roots: env.roots,
        }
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

impl AsRef<str> for WindowsGitPath {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl From<&WindowsGitPath> for OsString {
    fn from(path: &WindowsGitPath) -> Self {
        Self::from(format!(":{}", path.0))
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
    use std::fs;
    use std::process;

    use super::*;

    #[test]
    fn pathext_normalizes_case_deduplicates_and_falls_back_to_defaults() {
        let parsed = WindowsGitPathExt::from("exe; .cmd ; .EXE ; bat");
        assert_eq!(parsed.as_ref(), &[".EXE", ".CMD", ".BAT"]);
        let lookup = |tool: &str| {
            Vec::<PathBuf>::from(&WindowsGitToolLookup {
                tool: tool.to_string(),
                path_env: r"C:\Bin".to_string(),
                pathext: parsed.clone(),
                roots: WindowsGitInstallRoots::default(),
            })
        };
        assert_eq!(lookup("git.exe"), vec![PathBuf::from(r"C:\Bin\git.exe")]);
        assert_eq!(lookup("GH.CMD"), vec![PathBuf::from(r"C:\Bin\GH.CMD")]);
        assert_eq!(
            lookup("git"),
            vec![
                PathBuf::from(r"C:\Bin\git.EXE"),
                PathBuf::from(r"C:\Bin\git.CMD"),
                PathBuf::from(r"C:\Bin\git.BAT"),
            ]
        );
        assert_eq!(
            lookup("git.rs"),
            vec![
                PathBuf::from(r"C:\Bin\git.rs"),
                PathBuf::from(r"C:\Bin\git.rs.EXE"),
                PathBuf::from(r"C:\Bin\git.rs.CMD"),
                PathBuf::from(r"C:\Bin\git.rs.BAT"),
            ]
        );

        let fallback = WindowsGitPathExt::from(Some(" ;  ; "));
        assert_eq!(fallback.as_ref(), &[".EXE", ".CMD", ".BAT", ".COM"]);
    }

    #[test]
    fn lookup_generates_standard_git_and_gh_candidates_with_pathext_precedence() {
        let roots = WindowsGitInstallRoots {
            program_files: Some(r"C:\Program Files".into()),
            program_files_x86: Some(r"C:\Program Files (x86)".into()),
            local_app_data: Some(r"C:\Users\alice\AppData\Local".into()),
            user_profile: Some(r"C:\Users\alice".into()),
        };
        let git_lookup = WindowsGitToolLookup {
            tool: "git".into(),
            path_env: r#""C:\Tools\Bin"; C:\Custom\Git\cmd"#.into(),
            pathext: WindowsGitPathExt::default(),
            roots: roots.clone(),
        };
        let paths = Vec::<PathBuf>::from(&git_lookup);
        assert_eq!(paths[0], PathBuf::from(r"C:\Tools\Bin\git.EXE"));
        assert_eq!(paths[1], PathBuf::from(r"C:\Tools\Bin\git.CMD"));
        assert!(paths.contains(&PathBuf::from(r"C:\Program Files\Git\cmd\git.exe")));
        assert!(paths.contains(&PathBuf::from(r"C:\Program Files\Git\bin\git.exe")));
        assert!(paths.contains(&PathBuf::from(r"C:\Program Files (x86)\Git\cmd\git.exe")));
        assert!(paths.contains(&PathBuf::from(
            r"C:\Users\alice\AppData\Local\Programs\Git\cmd\git.exe"
        )));
        assert!(paths.contains(&PathBuf::from(r"C:\Users\alice\scoop\shims\git.exe")));

        let gh_lookup = WindowsGitToolLookup {
            tool: "gh".into(),
            path_env: String::new(),
            pathext: WindowsGitPathExt::default(),
            roots: WindowsGitInstallRoots {
                program_files_x86: None,
                ..roots
            },
        };
        let gh_candidates = Vec::<PathBuf>::from(&gh_lookup);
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
            ) && let Ok(entries) = fs::read_dir(parent)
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
        let root = env::temp_dir().join(format!("vmx972-git-lookup-{}", process::id()));
        let _ = fs::remove_dir_all(&root);
        let bin_dir = root.join("path-bin");
        let pf_dir = root.join("ProgramFiles");
        let git_cmd_dir = pf_dir.join("Git").join("cmd");
        fs::create_dir_all(&bin_dir).unwrap();
        fs::create_dir_all(&git_cmd_dir).unwrap();

        let fallback_git = git_cmd_dir.join("git.exe");
        fs::write(&fallback_git, b"stub-git").unwrap();

        let fallback_lookup = WindowsGitToolLookup {
            tool: "git".into(),
            path_env: bin_dir.to_string_lossy().into_owned(),
            pathext: WindowsGitPathExt::default(),
            roots: WindowsGitInstallRoots {
                program_files: Some(pf_dir.to_string_lossy().into_owned()),
                ..WindowsGitInstallRoots::default()
            },
        };
        assert_eq!(
            Vec::<PathBuf>::from(&fallback_lookup)
                .into_iter()
                .find_map(|candidate| probe(&candidate)),
            Some(fallback_git)
        );

        let cmd_git = bin_dir.join("git.cmd");
        let exe_git = bin_dir.join("git.exe");
        fs::write(&cmd_git, b"cmd").unwrap();
        assert_eq!(
            Vec::<PathBuf>::from(&fallback_lookup)
                .into_iter()
                .find_map(|candidate| probe(&candidate)),
            Some(cmd_git)
        );

        fs::write(&exe_git, b"exe").unwrap();
        assert_eq!(
            Vec::<PathBuf>::from(&fallback_lookup)
                .into_iter()
                .find_map(|candidate| probe(&candidate)),
            Some(exe_git)
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn windows_git_path_normalizes_separators_extended_prefixes_and_index_specs() {
        let rel = WindowsGitPath::from(r"src\core\command.rs");
        assert_eq!(rel.as_ref(), "src/core/command.rs");
        assert_eq!(Vec::<u8>::from(rel.clone()), b"src/core/command.rs");
        assert_eq!(OsString::from(&rel), OsString::from(":src/core/command.rs"));

        let extended = WindowsGitPath::from(r"\\?\C:\Users\alice\repo\\src\lib.rs");
        assert_eq!(extended.as_ref(), "C:/Users/alice/repo/src/lib.rs");

        let unc = WindowsGitPath::from(r"\\?\UNC\server\share\project\file.rs");
        assert_eq!(unc.as_ref(), "//server/share/project/file.rs");

        let drive_root = WindowsGitPath::from(r"C:\");
        assert_eq!(drive_root.as_ref(), "C:/");

        let wide = WindowsWidePath::from(Path::new(r"C:\repo\git.exe")).0;
        assert_eq!(wide.last().copied(), Some(0));
        assert_eq!(
            String::from_utf16(&wide[..wide.len() - 1]).unwrap(),
            r"C:\repo\git.exe"
        );
    }
}

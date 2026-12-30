#[cfg(target_os = "windows")]
use std::env;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WindowsShellKind {
    CustomComspec,
    PowerShell7,
    WindowsPowerShell,
    Cmd,
    GitBash,
    Wsl,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct WindowsShellCandidate {
    pub(super) kind: WindowsShellKind,
    pub(super) path: PathBuf,
}

struct WindowsJoinedPath(PathBuf);

impl From<(&str, &str)> for WindowsJoinedPath {
    fn from((base, suffix): (&str, &str)) -> Self {
        let trimmed = base.trim_end_matches(['\\', '/']);
        Self(PathBuf::from(format!(r"{trimmed}\{suffix}")))
    }
}

struct WindowsPathHit(Option<PathBuf>);

impl<F: Fn(&Path) -> bool> From<(Option<&str>, &str, &F)> for WindowsPathHit {
    fn from((raw_path, binary, exists): (Option<&str>, &str, &F)) -> Self {
        let Some(raw) = raw_path else {
            return Self(None);
        };
        for entry in raw.split(';') {
            let trimmed = entry.trim().trim_matches('"');
            if trimmed.is_empty() {
                continue;
            }
            let candidate = WindowsJoinedPath::from((trimmed, binary)).0;
            if exists(&candidate) {
                return Self(Some(candidate));
            }
        }
        Self(None)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct WindowsShellEnv {
    pub(super) comspec: Option<String>,
    pub(super) path: Option<String>,
    pub(super) program_files: Option<String>,
    pub(super) program_files_x86: Option<String>,
    pub(super) local_app_data: Option<String>,
    pub(super) system_root: Option<String>,
}

#[cfg(target_os = "windows")]
pub(super) struct ProcessWindowsShellEnv;

#[cfg(target_os = "windows")]
impl From<ProcessWindowsShellEnv> for WindowsShellEnv {
    fn from(_: ProcessWindowsShellEnv) -> Self {
        let mut env = Self::default();
        let mut windir = None;
        for (key, value) in env::vars() {
            if key.eq_ignore_ascii_case("COMSPEC") {
                env.comspec = Some(value);
            } else if key.eq_ignore_ascii_case("PATH") {
                env.path = Some(value);
            } else if key.eq_ignore_ascii_case("ProgramFiles") {
                env.program_files = Some(value);
            } else if key.eq_ignore_ascii_case("ProgramFiles(x86)") {
                env.program_files_x86 = Some(value);
            } else if key.eq_ignore_ascii_case("LOCALAPPDATA") {
                env.local_app_data = Some(value);
            } else if key.eq_ignore_ascii_case("SystemRoot") {
                env.system_root = Some(value);
            } else if key.eq_ignore_ascii_case("WINDIR") {
                windir = Some(value);
            }
        }
        if env.system_root.is_none() {
            env.system_root = windir;
        }
        env
    }
}

struct TrimmedComspec<'a>(Option<&'a str>);

impl<'a> From<&'a WindowsShellEnv> for TrimmedComspec<'a> {
    fn from(env: &'a WindowsShellEnv) -> Self {
        Self(
            env.comspec
                .as_deref()
                .map(|value| value.trim().trim_matches('"'))
                .filter(|value| !value.is_empty()),
        )
    }
}

struct IsCmdExe(bool);

impl From<&str> for IsCmdExe {
    fn from(raw: &str) -> Self {
        Self(
            raw.rsplit(['\\', '/'])
                .next()
                .is_some_and(|name| name.eq_ignore_ascii_case("cmd.exe")),
        )
    }
}

struct PwshCandidate(Option<WindowsShellCandidate>);

impl<F: Fn(&Path) -> bool> From<(&WindowsShellEnv, &F)> for PwshCandidate {
    fn from((env, exists): (&WindowsShellEnv, &F)) -> Self {
        let hit = WindowsPathHit::from((env.path.as_deref(), "pwsh.exe", exists))
            .0
            .or_else(|| {
                [
                    env.program_files
                        .as_deref()
                        .map(|r| WindowsJoinedPath::from((r, r"PowerShell\7\pwsh.exe")).0),
                    env.program_files
                        .as_deref()
                        .map(|r| WindowsJoinedPath::from((r, r"PowerShell\7-preview\pwsh.exe")).0),
                    env.local_app_data
                        .as_deref()
                        .map(|r| WindowsJoinedPath::from((r, r"Microsoft\WindowsApps\pwsh.exe")).0),
                ]
                .into_iter()
                .flatten()
                .find(|path| exists(path))
            });
        Self(hit.map(|path| WindowsShellCandidate {
            kind: WindowsShellKind::PowerShell7,
            path,
        }))
    }
}

struct GitBashCandidate(Option<WindowsShellCandidate>);

impl<F: Fn(&Path) -> bool> From<(&WindowsShellEnv, &F)> for GitBashCandidate {
    fn from((env, exists): (&WindowsShellEnv, &F)) -> Self {
        let hit = [
            env.program_files
                .as_deref()
                .map(|r| WindowsJoinedPath::from((r, r"Git\bin\bash.exe")).0),
            env.program_files
                .as_deref()
                .map(|r| WindowsJoinedPath::from((r, r"Git\usr\bin\bash.exe")).0),
            env.program_files_x86
                .as_deref()
                .map(|r| WindowsJoinedPath::from((r, r"Git\bin\bash.exe")).0),
            env.local_app_data
                .as_deref()
                .map(|r| WindowsJoinedPath::from((r, r"Programs\Git\bin\bash.exe")).0),
        ]
        .into_iter()
        .flatten()
        .find(|path| exists(path));
        Self(hit.map(|path| WindowsShellCandidate {
            kind: WindowsShellKind::GitBash,
            path,
        }))
    }
}

pub(super) struct AvailableWindowsShells(pub(super) Vec<WindowsShellCandidate>);

impl<F: Fn(&Path) -> bool> From<(&WindowsShellEnv, &F)> for AvailableWindowsShells {
    fn from((env, exists): (&WindowsShellEnv, &F)) -> Self {
        let mut found = Vec::new();
        let comspec = TrimmedComspec::from(env).0;
        if let Some(custom) = comspec.filter(|value| !IsCmdExe::from(*value).0)
            && exists(Path::new(custom))
        {
            found.push(WindowsShellCandidate {
                kind: WindowsShellKind::CustomComspec,
                path: PathBuf::from(custom),
            });
        }
        let pwsh = PwshCandidate::from((env, exists)).0;
        let powershell = WindowsPathHit::from((env.path.as_deref(), "powershell.exe", exists))
            .0
            .or_else(|| {
                env.system_root
                    .as_deref()
                    .map(|r| {
                        WindowsJoinedPath::from((
                            r,
                            r"System32\WindowsPowerShell\v1.0\powershell.exe",
                        ))
                        .0
                    })
                    .filter(|path| exists(path))
            })
            .map(|path| WindowsShellCandidate {
                kind: WindowsShellKind::WindowsPowerShell,
                path,
            });
        let cmd = comspec
            .filter(|value| IsCmdExe::from(*value).0)
            .map(PathBuf::from)
            .filter(|path| exists(path))
            .or_else(|| WindowsPathHit::from((env.path.as_deref(), "cmd.exe", exists)).0)
            .or_else(|| {
                env.system_root
                    .as_deref()
                    .map(|r| WindowsJoinedPath::from((r, r"System32\cmd.exe")).0)
                    .filter(|path| exists(path))
            })
            .map(|path| WindowsShellCandidate {
                kind: WindowsShellKind::Cmd,
                path,
            });
        let git_bash = GitBashCandidate::from((env, exists)).0;
        let wsl = WindowsPathHit::from((env.path.as_deref(), "wsl.exe", exists))
            .0
            .or_else(|| {
                env.system_root
                    .as_deref()
                    .map(|r| WindowsJoinedPath::from((r, r"System32\wsl.exe")).0)
                    .filter(|path| exists(path))
            })
            .map(|path| WindowsShellCandidate {
                kind: WindowsShellKind::Wsl,
                path,
            });
        found.extend([pwsh, powershell, cmd, git_bash, wsl].into_iter().flatten());
        Self(found)
    }
}

pub(super) struct ResolvedWindowsShell(pub(super) String);

impl<F: Fn(&Path) -> bool> From<(&WindowsShellEnv, F)> for ResolvedWindowsShell {
    fn from((env, exists): (&WindowsShellEnv, F)) -> Self {
        if let Some(first) = AvailableWindowsShells::from((env, &exists))
            .0
            .into_iter()
            .next()
        {
            return Self(first.path.to_string_lossy().into_owned());
        }
        Self(
            TrimmedComspec::from(env)
                .0
                .map(str::to_string)
                .unwrap_or_else(|| "cmd.exe".to_string()),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn standard_env() -> WindowsShellEnv {
        WindowsShellEnv {
            comspec: Some(r"C:\Windows\System32\cmd.exe".to_string()),
            path: Some(
                r#""C:\Program Files\PowerShell\7";C:\Windows\System32\WindowsPowerShell\v1.0;C:\Windows\System32"#
                    .to_string(),
            ),
            program_files: Some(r"C:\Program Files".to_string()),
            program_files_x86: Some(r"C:\Program Files (x86)".to_string()),
            local_app_data: Some(r"C:\Users\alice\AppData\Local".to_string()),
            system_root: Some(r"C:\Windows".to_string()),
        }
    }

    #[test]
    fn cascades_pwsh_then_windows_powershell_then_cmd_then_git_bash_then_wsl() {
        let env = standard_env();

        let all = HashSet::from([
            r"C:\Program Files\PowerShell\7\pwsh.exe",
            r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe",
            r"C:\Windows\System32\cmd.exe",
            r"C:\Program Files\Git\bin\bash.exe",
            r"C:\Windows\System32\wsl.exe",
        ]);
        assert_eq!(
            ResolvedWindowsShell::from((&env, |path: &Path| {
                all.contains(path.to_str().unwrap_or_default())
            }))
            .0,
            r"C:\Program Files\PowerShell\7\pwsh.exe"
        );
        let available = AvailableWindowsShells::from((&env, &|path: &Path| {
            all.contains(path.to_str().unwrap_or_default())
        }))
        .0;
        let kinds: Vec<WindowsShellKind> = available.iter().map(|entry| entry.kind).collect();
        assert_eq!(
            kinds,
            vec![
                WindowsShellKind::PowerShell7,
                WindowsShellKind::WindowsPowerShell,
                WindowsShellKind::Cmd,
                WindowsShellKind::GitBash,
                WindowsShellKind::Wsl,
            ]
        );

        let no_pwsh = HashSet::from([
            r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe",
            r"C:\Windows\System32\cmd.exe",
        ]);
        assert_eq!(
            ResolvedWindowsShell::from((&env, |path: &Path| {
                no_pwsh.contains(path.to_str().unwrap_or_default())
            }))
            .0,
            r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"
        );

        let only_cmd = HashSet::from([r"C:\Windows\System32\cmd.exe"]);
        assert_eq!(
            ResolvedWindowsShell::from((&env, |path: &Path| {
                only_cmd.contains(path.to_str().unwrap_or_default())
            }))
            .0,
            r"C:\Windows\System32\cmd.exe"
        );

        let only_git_bash = HashSet::from([r"C:\Program Files\Git\bin\bash.exe"]);
        assert_eq!(
            ResolvedWindowsShell::from((&env, |path: &Path| {
                only_git_bash.contains(path.to_str().unwrap_or_default())
            }))
            .0,
            r"C:\Program Files\Git\bin\bash.exe"
        );

        let only_wsl = HashSet::from([r"C:\Windows\System32\wsl.exe"]);
        assert_eq!(
            ResolvedWindowsShell::from((&env, |path: &Path| {
                only_wsl.contains(path.to_str().unwrap_or_default())
            }))
            .0,
            r"C:\Windows\System32\wsl.exe"
        );
    }

    #[test]
    fn respects_custom_non_cmd_comspec_and_falls_back_cleanly_when_empty() {
        let mut env = standard_env();
        env.comspec = Some(r"C:\Tools\nu.exe".to_string());
        let existing = HashSet::from([
            r"C:\Tools\nu.exe",
            r"C:\Program Files\PowerShell\7\pwsh.exe",
        ]);
        assert_eq!(
            ResolvedWindowsShell::from((&env, |path: &Path| {
                existing.contains(path.to_str().unwrap_or_default())
            }))
            .0,
            r"C:\Tools\nu.exe"
        );

        let fallback_comspec = WindowsShellEnv {
            comspec: Some(r"C:\Windows\System32\cmd.exe".to_string()),
            ..Default::default()
        };
        assert_eq!(
            ResolvedWindowsShell::from((&fallback_comspec, |_: &Path| false)).0,
            r"C:\Windows\System32\cmd.exe"
        );

        assert_eq!(
            ResolvedWindowsShell::from((&WindowsShellEnv::default(), |_: &Path| false)).0,
            "cmd.exe"
        );
    }

    #[test]
    fn locates_pwsh_and_git_bash_from_standard_install_roots_without_path() {
        let env = WindowsShellEnv {
            program_files: Some(r"C:\Program Files\".to_string()),
            local_app_data: Some(r"C:\Users\alice\AppData\Local".to_string()),
            ..Default::default()
        };
        let preview = HashSet::from([r"C:\Program Files\PowerShell\7-preview\pwsh.exe"]);
        assert_eq!(
            ResolvedWindowsShell::from((&env, |path: &Path| {
                preview.contains(path.to_str().unwrap_or_default())
            }))
            .0,
            r"C:\Program Files\PowerShell\7-preview\pwsh.exe"
        );

        let user_git = HashSet::from([r"C:\Users\alice\AppData\Local\Programs\Git\bin\bash.exe"]);
        assert_eq!(
            ResolvedWindowsShell::from((&env, |path: &Path| {
                user_git.contains(path.to_str().unwrap_or_default())
            }))
            .0,
            r"C:\Users\alice\AppData\Local\Programs\Git\bin\bash.exe"
        );
    }
}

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

struct WindowsPathSearch(String);

impl WindowsPathSearch {
    fn find_on_path(
        raw_path: Option<&str>,
        binary: &str,
        exists: &impl Fn(&Path) -> bool,
    ) -> Option<PathBuf> {
        let search = Self(raw_path?.to_string());
        for entry in search.0.split(';') {
            let trimmed = entry.trim().trim_matches('"');
            if trimmed.is_empty() {
                continue;
            }
            let candidate = Self::join_win(trimmed, binary);
            if exists(&candidate) {
                return Some(candidate);
            }
        }
        None
    }

    fn first_existing<const N: usize>(
        candidates: [Option<PathBuf>; N],
        exists: &impl Fn(&Path) -> bool,
    ) -> Option<PathBuf> {
        candidates.into_iter().flatten().find(|path| exists(path))
    }

    fn join_win(base: &str, suffix: &str) -> PathBuf {
        let trimmed = base.trim_end_matches(['\\', '/']);
        PathBuf::from(format!(r"{trimmed}\{suffix}"))
    }
}

impl WindowsShellCandidate {
    fn from_path(kind: WindowsShellKind, path: PathBuf) -> Self {
        Self { kind, path }
    }

    fn find_pwsh(env: &WindowsShellEnv, exists: &impl Fn(&Path) -> bool) -> Option<Self> {
        let candidates = [
            env.program_files
                .as_deref()
                .map(|r| WindowsPathSearch::join_win(r, r"PowerShell\7\pwsh.exe")),
            env.program_files
                .as_deref()
                .map(|r| WindowsPathSearch::join_win(r, r"PowerShell\7-preview\pwsh.exe")),
            env.local_app_data
                .as_deref()
                .map(|r| WindowsPathSearch::join_win(r, r"Microsoft\WindowsApps\pwsh.exe")),
        ];
        WindowsPathSearch::find_on_path(env.path.as_deref(), "pwsh.exe", exists)
            .or_else(|| WindowsPathSearch::first_existing(candidates, exists))
            .map(|path| Self::from_path(WindowsShellKind::PowerShell7, path))
    }

    fn find_powershell(env: &WindowsShellEnv, exists: &impl Fn(&Path) -> bool) -> Option<Self> {
        let candidates = [env.system_root.as_deref().map(|r| {
            WindowsPathSearch::join_win(r, r"System32\WindowsPowerShell\v1.0\powershell.exe")
        })];
        WindowsPathSearch::find_on_path(env.path.as_deref(), "powershell.exe", exists)
            .or_else(|| WindowsPathSearch::first_existing(candidates, exists))
            .map(|path| Self::from_path(WindowsShellKind::WindowsPowerShell, path))
    }

    fn find_cmd(
        env: &WindowsShellEnv,
        comspec: Option<&str>,
        exists: &impl Fn(&Path) -> bool,
    ) -> Option<Self> {
        let from_comspec = comspec
            .filter(|value| WindowsShellEnv::is_cmd_exe(value))
            .map(PathBuf::from)
            .filter(|path| exists(path));
        let candidates = [env
            .system_root
            .as_deref()
            .map(|r| WindowsPathSearch::join_win(r, r"System32\cmd.exe"))];
        from_comspec
            .or_else(|| WindowsPathSearch::find_on_path(env.path.as_deref(), "cmd.exe", exists))
            .or_else(|| WindowsPathSearch::first_existing(candidates, exists))
            .map(|path| Self::from_path(WindowsShellKind::Cmd, path))
    }

    fn find_git_bash(env: &WindowsShellEnv, exists: &impl Fn(&Path) -> bool) -> Option<Self> {
        let candidates = [
            env.program_files
                .as_deref()
                .map(|r| WindowsPathSearch::join_win(r, r"Git\bin\bash.exe")),
            env.program_files
                .as_deref()
                .map(|r| WindowsPathSearch::join_win(r, r"Git\usr\bin\bash.exe")),
            env.program_files_x86
                .as_deref()
                .map(|r| WindowsPathSearch::join_win(r, r"Git\bin\bash.exe")),
            env.local_app_data
                .as_deref()
                .map(|r| WindowsPathSearch::join_win(r, r"Programs\Git\bin\bash.exe")),
        ];
        WindowsPathSearch::first_existing(candidates, exists)
            .map(|path| Self::from_path(WindowsShellKind::GitBash, path))
    }

    fn find_wsl(env: &WindowsShellEnv, exists: &impl Fn(&Path) -> bool) -> Option<Self> {
        let candidates = [env
            .system_root
            .as_deref()
            .map(|r| WindowsPathSearch::join_win(r, r"System32\wsl.exe"))];
        WindowsPathSearch::find_on_path(env.path.as_deref(), "wsl.exe", exists)
            .or_else(|| WindowsPathSearch::first_existing(candidates, exists))
            .map(|path| Self::from_path(WindowsShellKind::Wsl, path))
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

impl WindowsShellEnv {
    #[cfg(target_os = "windows")]
    pub(super) fn from_process_env() -> Self {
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

    #[cfg(target_os = "windows")]
    pub(super) fn resolve_default(&self) -> String {
        self.resolve_with(Path::is_file)
    }

    pub(super) fn resolve_with(&self, exists: impl Fn(&Path) -> bool) -> String {
        if let Some(first) = self.detect_available(&exists).into_iter().next() {
            return first.path.to_string_lossy().into_owned();
        }
        self.trimmed_comspec()
            .map(str::to_string)
            .unwrap_or_else(|| "cmd.exe".to_string())
    }

    pub(super) fn detect_available(
        &self,
        exists: impl Fn(&Path) -> bool,
    ) -> Vec<WindowsShellCandidate> {
        let mut found = Vec::new();
        let comspec = self.trimmed_comspec();
        if let Some(custom) = comspec.filter(|value| !Self::is_cmd_exe(value))
            && exists(Path::new(custom))
        {
            found.push(WindowsShellCandidate::from_path(
                WindowsShellKind::CustomComspec,
                PathBuf::from(custom),
            ));
        }
        for candidate in [
            WindowsShellCandidate::find_pwsh(self, &exists),
            WindowsShellCandidate::find_powershell(self, &exists),
            WindowsShellCandidate::find_cmd(self, comspec, &exists),
            WindowsShellCandidate::find_git_bash(self, &exists),
            WindowsShellCandidate::find_wsl(self, &exists),
        ]
        .into_iter()
        .flatten()
        {
            found.push(candidate);
        }
        found
    }

    fn trimmed_comspec(&self) -> Option<&str> {
        self.comspec
            .as_deref()
            .map(|value| value.trim().trim_matches('"'))
            .filter(|value| !value.is_empty())
    }

    fn is_cmd_exe(raw: &str) -> bool {
        raw.rsplit(['\\', '/'])
            .next()
            .is_some_and(|name| name.eq_ignore_ascii_case("cmd.exe"))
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
            env.resolve_with(|path| all.contains(path.to_str().unwrap_or_default())),
            r"C:\Program Files\PowerShell\7\pwsh.exe"
        );
        let available =
            env.detect_available(|path| all.contains(path.to_str().unwrap_or_default()));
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
            env.resolve_with(|path| no_pwsh.contains(path.to_str().unwrap_or_default())),
            r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"
        );

        let only_cmd = HashSet::from([r"C:\Windows\System32\cmd.exe"]);
        assert_eq!(
            env.resolve_with(|path| only_cmd.contains(path.to_str().unwrap_or_default())),
            r"C:\Windows\System32\cmd.exe"
        );

        let only_git_bash = HashSet::from([r"C:\Program Files\Git\bin\bash.exe"]);
        assert_eq!(
            env.resolve_with(|path| only_git_bash.contains(path.to_str().unwrap_or_default())),
            r"C:\Program Files\Git\bin\bash.exe"
        );

        let only_wsl = HashSet::from([r"C:\Windows\System32\wsl.exe"]);
        assert_eq!(
            env.resolve_with(|path| only_wsl.contains(path.to_str().unwrap_or_default())),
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
            env.resolve_with(|path| existing.contains(path.to_str().unwrap_or_default())),
            r"C:\Tools\nu.exe"
        );

        let fallback_comspec = WindowsShellEnv {
            comspec: Some(r"C:\Windows\System32\cmd.exe".to_string()),
            ..Default::default()
        };
        assert_eq!(
            fallback_comspec.resolve_with(|_| false),
            r"C:\Windows\System32\cmd.exe"
        );

        assert_eq!(
            WindowsShellEnv::default().resolve_with(|_| false),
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
            env.resolve_with(|path| preview.contains(path.to_str().unwrap_or_default())),
            r"C:\Program Files\PowerShell\7-preview\pwsh.exe"
        );

        let user_git = HashSet::from([r"C:\Users\alice\AppData\Local\Programs\Git\bin\bash.exe"]);
        assert_eq!(
            env.resolve_with(|path| user_git.contains(path.to_str().unwrap_or_default())),
            r"C:\Users\alice\AppData\Local\Programs\Git\bin\bash.exe"
        );
    }
}

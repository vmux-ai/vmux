use std::path::{Path, PathBuf};

use super::{DEFAULT_URI_SCHEME, UniquePathVec, ValidatedText};

pub const LINUX_DESKTOP_ENTRY_ID: &str = "vmux.desktop";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinuxDesktopSearch {
    pub env_override: Option<String>,
    pub current_exe_dir: Option<PathBuf>,
    pub path_entries: Vec<PathBuf>,
}

impl LinuxDesktopSearch {
    pub fn explicit_override(&self) -> Option<PathBuf> {
        let cleaned = self
            .env_override
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())?;
        cleaned.contains('/').then(|| PathBuf::from(cleaned))
    }

    pub fn candidates(&self) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        let mut out = UniquePathVec(&mut paths);
        if let Some(cleaned) = self
            .env_override
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            if cleaned.contains('/') {
                out.push(PathBuf::from(cleaned));
            } else {
                if let Some(dir) = &self.current_exe_dir {
                    out.push(dir.join(cleaned));
                }
                for dir in &self.path_entries {
                    if !dir.as_os_str().is_empty() {
                        out.push(dir.join(cleaned));
                    }
                }
            }
        }
        if let Some(dir) = &self.current_exe_dir {
            out.push(dir.join("vmux-desktop"));
            out.push(dir.join("vmux_desktop"));
        }
        for dir in &self.path_entries {
            if !dir.as_os_str().is_empty() {
                out.push(dir.join("vmux-desktop"));
                out.push(dir.join("vmux_desktop"));
            }
        }
        paths
    }

    pub fn resolve<F>(&self, mut is_executable: F) -> Option<PathBuf>
    where
        F: FnMut(&Path) -> bool,
    {
        self.candidates()
            .into_iter()
            .find(|candidate| is_executable(candidate))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct XdgDataDirs {
    pub xdg_data_home: Option<String>,
    pub home: Option<String>,
}

impl XdgDataDirs {
    pub fn applications_dir(&self) -> Option<PathBuf> {
        if let Some(xdg) = self
            .xdg_data_home
            .as_deref()
            .map(str::trim)
            .filter(|value| value.starts_with('/'))
        {
            return Some(PathBuf::from(xdg).join("applications"));
        }
        let home = self
            .home
            .as_deref()
            .map(str::trim)
            .filter(|value| value.starts_with('/'))?;
        Some(
            PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("applications"),
        )
    }

    pub fn desktop_entry_path(&self, file_name: &str) -> Option<PathBuf> {
        let trimmed = file_name.trim();
        if trimmed.is_empty()
            || trimmed.contains('/')
            || trimmed.contains('\\')
            || trimmed == "."
            || trimmed == ".."
            || trimmed.chars().any(char::is_control)
        {
            return None;
        }
        Some(self.applications_dir()?.join(trimmed))
    }

    pub fn vmux_desktop_path(&self) -> Option<PathBuf> {
        self.desktop_entry_path(LINUX_DESKTOP_ENTRY_ID)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinuxDesktopEntrySpec {
    pub desktop_id: String,
    pub name: String,
    pub comment: String,
    pub executable: String,
    pub icon: String,
    pub scheme: String,
    pub startup_wm_class: String,
}

impl LinuxDesktopEntrySpec {
    pub fn new(executable: impl Into<String>) -> Result<Self, String> {
        let raw = executable.into();
        let executable = ValidatedText(&raw).executable()?;
        Ok(Self {
            desktop_id: LINUX_DESKTOP_ENTRY_ID.to_string(),
            name: "Vmux".to_string(),
            comment: "AI-native workspace for terminals, editors, browsers, and agents".to_string(),
            executable,
            icon: "vmux".to_string(),
            scheme: DEFAULT_URI_SCHEME.to_string(),
            startup_wm_class: "vmux".to_string(),
        })
    }

    pub fn with_scheme(mut self, scheme: impl Into<String>) -> Result<Self, String> {
        let raw = scheme.into();
        self.scheme = ValidatedText(&raw).scheme()?;
        Ok(self)
    }

    pub fn mime_type(&self) -> String {
        format!("x-scheme-handler/{}", self.scheme)
    }

    pub fn exec_line(&self) -> String {
        format!(
            "{} %u",
            FreedesktopValue(&self.executable).escape_exec_arg()
        )
    }

    pub fn xdg_mime_args(&self) -> Vec<String> {
        vec![
            "default".to_string(),
            self.desktop_id.clone(),
            self.mime_type(),
        ]
    }

    pub fn render(&self) -> String {
        let name = FreedesktopValue(&self.name).escape_string();
        let comment = FreedesktopValue(&self.comment).escape_string();
        let exec = self.exec_line();
        let try_exec = FreedesktopValue(&self.executable).escape_string();
        let icon = FreedesktopValue(&self.icon).escape_string();
        let mime = self.mime_type();
        let wm_class = FreedesktopValue(&self.startup_wm_class).escape_string();
        [
            "[Desktop Entry]".to_string(),
            "Version=1.0".to_string(),
            "Type=Application".to_string(),
            format!("Name={name}"),
            format!("Comment={comment}"),
            format!("Exec={exec}"),
            format!("TryExec={try_exec}"),
            format!("Icon={icon}"),
            "Terminal=false".to_string(),
            "Categories=Development;IDE;TerminalEmulator;".to_string(),
            format!("MimeType={mime};"),
            format!("StartupWMClass={wm_class}"),
            "StartupNotify=true".to_string(),
            String::new(),
        ]
        .join("\n")
    }
}

struct FreedesktopValue<'a>(&'a str);

impl FreedesktopValue<'_> {
    fn escape_string(&self) -> String {
        let mut out = String::with_capacity(self.0.len());
        for (index, ch) in self.0.chars().enumerate() {
            match ch {
                ' ' if index == 0 => out.push_str(r"\s"),
                '\\' => out.push_str(r"\\"),
                '\n' => out.push_str(r"\n"),
                '\t' => out.push_str(r"\t"),
                '\r' => out.push_str(r"\r"),
                _ => out.push(ch),
            }
        }
        out
    }

    fn escape_exec_arg(&self) -> String {
        let needs_quoting = self.0.is_empty()
            || self.0.chars().any(|ch| {
                matches!(
                    ch,
                    ' ' | '\t'
                        | '\n'
                        | '"'
                        | '\''
                        | '\\'
                        | '>'
                        | '<'
                        | '~'
                        | '|'
                        | '&'
                        | ';'
                        | '$'
                        | '*'
                        | '?'
                        | '#'
                        | '('
                        | ')'
                        | '`'
                )
            });
        let mut quoted = String::with_capacity(self.0.len() + 2);
        if needs_quoting {
            quoted.push('"');
            for ch in self.0.chars() {
                match ch {
                    '"' | '`' | '$' | '\\' => {
                        quoted.push('\\');
                        quoted.push(ch);
                    }
                    '%' => quoted.push_str("%%"),
                    _ => quoted.push(ch),
                }
            }
            quoted.push('"');
        } else {
            for ch in self.0.chars() {
                if ch == '%' {
                    quoted.push_str("%%");
                } else {
                    quoted.push(ch);
                }
            }
        }
        FreedesktopValue(&quoted).escape_string()
    }
}

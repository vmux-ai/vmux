use std::path::{Path, PathBuf};

use super::{DEFAULT_URI_SCHEME, UniquePathVec, ValidatedText};

pub const WINDOWS_URI_REGISTRY_ROOT: &str = r"HKCU\Software\Classes\vmux";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowsDesktopSearch {
    pub env_override: Option<String>,
    pub current_exe_dir: Option<PathBuf>,
    pub local_app_data: Option<String>,
    pub path_entries: Vec<PathBuf>,
}

impl WindowsDesktopSearch {
    pub fn explicit_override(&self) -> Option<PathBuf> {
        let cleaned = self
            .env_override
            .as_deref()
            .and_then(|raw| WindowsText(raw).unquoted_trimmed())?;
        WindowsText(cleaned)
            .is_explicit_path()
            .then(|| PathBuf::from(cleaned))
    }

    pub fn candidates(&self) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        let mut out = UniquePathVec(&mut paths);
        if let Some(cleaned) = self
            .env_override
            .as_deref()
            .and_then(|raw| WindowsText(raw).unquoted_trimmed())
        {
            if WindowsText(cleaned).is_explicit_path() {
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
            out.push(dir.join("vmux_desktop.exe"));
            out.push(dir.join("Vmux.exe"));
        }
        if let Some(local) = self
            .local_app_data
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            out.push(WindowsText(local).join_segments(&["Programs", "Vmux", "Vmux.exe"]));
            out.push(WindowsText(local).join_segments(&["Programs", "Vmux", "vmux_desktop.exe"]));
        }
        for dir in &self.path_entries {
            if !dir.as_os_str().is_empty() {
                out.push(dir.join("vmux_desktop.exe"));
                out.push(dir.join("Vmux.exe"));
            }
        }
        paths
    }

    pub fn resolve<F>(&self, mut is_file: F) -> Option<PathBuf>
    where
        F: FnMut(&Path) -> bool,
    {
        self.candidates()
            .into_iter()
            .find(|candidate| is_file(candidate))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowsRegistryEntry {
    pub key: String,
    pub value_name: Option<String>,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowsUriHandlerSpec {
    pub scheme: String,
    pub display_name: String,
    pub executable: String,
}

impl WindowsUriHandlerSpec {
    pub fn new(executable: impl Into<String>) -> Result<Self, String> {
        let raw = executable.into();
        let executable = ValidatedText(&raw).executable()?;
        Ok(Self {
            scheme: DEFAULT_URI_SCHEME.to_string(),
            display_name: "URL:Vmux Protocol".to_string(),
            executable,
        })
    }

    pub fn with_scheme(mut self, scheme: impl Into<String>) -> Result<Self, String> {
        let raw = scheme.into();
        self.scheme = ValidatedText(&raw).scheme()?;
        Ok(self)
    }

    pub fn with_display_name(mut self, name: impl Into<String>) -> Result<Self, String> {
        let raw = name.into();
        self.display_name = ValidatedText(&raw).single_line("display name")?;
        Ok(self)
    }

    pub fn registry_root(&self) -> String {
        format!(r"HKCU\Software\Classes\{}", self.scheme)
    }

    pub fn command_line(&self) -> String {
        format!(
            "{} \"%1\"",
            WindowsText(&self.executable).quote_command_arg()
        )
    }

    pub fn default_icon(&self) -> String {
        format!("{},0", WindowsText(&self.executable).quote_command_arg())
    }

    pub fn entries(&self) -> Vec<WindowsRegistryEntry> {
        let root = self.registry_root();
        vec![
            WindowsRegistryEntry {
                key: root.clone(),
                value_name: None,
                value: self.display_name.clone(),
            },
            WindowsRegistryEntry {
                key: root.clone(),
                value_name: Some("URL Protocol".to_string()),
                value: String::new(),
            },
            WindowsRegistryEntry {
                key: format!(r"{root}\DefaultIcon"),
                value_name: None,
                value: self.default_icon(),
            },
            WindowsRegistryEntry {
                key: format!(r"{root}\shell\open\command"),
                value_name: None,
                value: self.command_line(),
            },
        ]
    }

    pub fn render_reg(&self) -> String {
        let root = format!(r"HKEY_CURRENT_USER\Software\Classes\{}", self.scheme);
        let display = WindowsText(&self.display_name).escape_reg_string();
        let icon = WindowsText(&self.default_icon()).escape_reg_string();
        let command = WindowsText(&self.command_line()).escape_reg_string();
        [
            "Windows Registry Editor Version 5.00".to_string(),
            String::new(),
            format!("[{root}]"),
            format!("@=\"{display}\""),
            "\"URL Protocol\"=\"\"".to_string(),
            String::new(),
            format!(r"[{root}\DefaultIcon]"),
            format!("@=\"{icon}\""),
            String::new(),
            format!(r"[{root}\shell\open\command]"),
            format!("@=\"{command}\""),
            String::new(),
        ]
        .join("\r\n")
    }
}

struct WindowsText<'a>(&'a str);

impl<'a> WindowsText<'a> {
    fn unquoted_trimmed(&self) -> Option<&'a str> {
        let trimmed = self.0.trim();
        let unquoted = trimmed
            .strip_prefix('"')
            .and_then(|rest| rest.strip_suffix('"'))
            .unwrap_or(trimmed)
            .trim();
        (!unquoted.is_empty()).then_some(unquoted)
    }

    fn is_explicit_path(&self) -> bool {
        let bytes = self.0.as_bytes();
        self.0.contains('\\')
            || self.0.contains('/')
            || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
    }

    fn join_segments(&self, segments: &[&str]) -> PathBuf {
        let bytes = self.0.as_bytes();
        let windows_style = self.0.contains('\\')
            || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':');
        if windows_style {
            let mut joined = self.0.trim_end_matches(['\\', '/']).to_string();
            for segment in segments {
                joined.push('\\');
                joined.push_str(segment);
            }
            PathBuf::from(joined)
        } else {
            let mut path = PathBuf::from(self.0);
            for segment in segments {
                path.push(segment);
            }
            path
        }
    }

    fn quote_command_arg(&self) -> String {
        let mut out = String::with_capacity(self.0.len() + 2);
        out.push('"');
        let mut backslashes = 0usize;
        for ch in self.0.chars() {
            if ch == '\\' {
                backslashes += 1;
            } else if ch == '"' {
                for _ in 0..(backslashes * 2 + 1) {
                    out.push('\\');
                }
                out.push('"');
                backslashes = 0;
            } else {
                for _ in 0..backslashes {
                    out.push('\\');
                }
                backslashes = 0;
                out.push(ch);
            }
        }
        for _ in 0..(backslashes * 2) {
            out.push('\\');
        }
        out.push('"');
        out
    }

    fn escape_reg_string(&self) -> String {
        let mut out = String::with_capacity(self.0.len());
        for ch in self.0.chars() {
            match ch {
                '\\' => out.push_str(r"\\"),
                '"' => out.push_str(r#"\""#),
                _ => out.push(ch),
            }
        }
        out
    }
}

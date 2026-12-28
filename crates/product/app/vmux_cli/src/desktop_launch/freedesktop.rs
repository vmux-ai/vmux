use std::path::PathBuf;

use super::{DEFAULT_URI_SCHEME, UniquePathVec, ValidatedSingleLine, ValidatedUriScheme};

pub const LINUX_DESKTOP_ENTRY_ID: &str = "vmux.desktop";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinuxDesktopSearch {
    pub env_override: Option<String>,
    pub current_exe_dir: Option<PathBuf>,
    pub path_entries: Vec<PathBuf>,
}

impl From<&LinuxDesktopSearch> for Option<PathBuf> {
    fn from(search: &LinuxDesktopSearch) -> Self {
        let cleaned = search
            .env_override
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())?;
        cleaned.contains('/').then(|| PathBuf::from(cleaned))
    }
}

impl From<&LinuxDesktopSearch> for Vec<PathBuf> {
    fn from(search: &LinuxDesktopSearch) -> Self {
        let mut paths = Vec::new();
        let mut out = UniquePathVec(&mut paths);
        if let Some(cleaned) = search
            .env_override
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            if cleaned.contains('/') {
                out.extend([PathBuf::from(cleaned)]);
            } else {
                if let Some(dir) = &search.current_exe_dir {
                    out.extend([dir.join(cleaned)]);
                }
                for dir in &search.path_entries {
                    if !dir.as_os_str().is_empty() {
                        out.extend([dir.join(cleaned)]);
                    }
                }
            }
        }
        if let Some(dir) = &search.current_exe_dir {
            out.extend([dir.join("vmux-desktop"), dir.join("vmux_desktop")]);
        }
        for dir in &search.path_entries {
            if !dir.as_os_str().is_empty() {
                out.extend([dir.join("vmux-desktop"), dir.join("vmux_desktop")]);
            }
        }
        paths
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct XdgDataDirs {
    pub xdg_data_home: Option<String>,
    pub home: Option<String>,
}

pub struct XdgDesktopEntryQuery<'a>(pub &'a XdgDataDirs, pub &'a str);

impl From<XdgDesktopEntryQuery<'_>> for Option<PathBuf> {
    fn from(XdgDesktopEntryQuery(dirs, file_name): XdgDesktopEntryQuery<'_>) -> Self {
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
        let applications = if let Some(xdg) = dirs
            .xdg_data_home
            .as_deref()
            .map(str::trim)
            .filter(|value| value.starts_with('/'))
        {
            PathBuf::from(xdg).join("applications")
        } else {
            let home = dirs
                .home
                .as_deref()
                .map(str::trim)
                .filter(|value| value.starts_with('/'))?;
            PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("applications")
        };
        Some(applications.join(trimmed))
    }
}

impl From<&XdgDataDirs> for Option<PathBuf> {
    fn from(dirs: &XdgDataDirs) -> Self {
        Option::<PathBuf>::from(XdgDesktopEntryQuery(dirs, LINUX_DESKTOP_ENTRY_ID))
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

impl TryFrom<&str> for LinuxDesktopEntrySpec {
    type Error = String;

    fn try_from(executable: &str) -> Result<Self, Self::Error> {
        Self::try_from((executable, DEFAULT_URI_SCHEME))
    }
}

impl TryFrom<(&str, &str)> for LinuxDesktopEntrySpec {
    type Error = String;

    fn try_from((executable, scheme): (&str, &str)) -> Result<Self, Self::Error> {
        let executable = String::try_from(ValidatedSingleLine(executable, "executable path"))?;
        let scheme = String::try_from(ValidatedUriScheme(scheme))?;
        Ok(Self {
            desktop_id: LINUX_DESKTOP_ENTRY_ID.to_string(),
            name: "Vmux".to_string(),
            comment: "AI-native workspace for terminals, editors, browsers, and agents".to_string(),
            executable,
            icon: "vmux".to_string(),
            scheme,
            startup_wm_class: "vmux".to_string(),
        })
    }
}

impl From<&LinuxDesktopEntrySpec> for Vec<String> {
    fn from(spec: &LinuxDesktopEntrySpec) -> Self {
        vec![
            "default".to_string(),
            spec.desktop_id.clone(),
            format!("x-scheme-handler/{}", spec.scheme),
        ]
    }
}

impl From<&LinuxDesktopEntrySpec> for String {
    fn from(spec: &LinuxDesktopEntrySpec) -> Self {
        let name = String::from(EscapedDesktopString(&spec.name));
        let comment = String::from(EscapedDesktopString(&spec.comment));
        let exec = format!("{} %u", String::from(EscapedExecArg(&spec.executable)));
        let try_exec = String::from(EscapedDesktopString(&spec.executable));
        let icon = String::from(EscapedDesktopString(&spec.icon));
        let mime = format!("x-scheme-handler/{}", spec.scheme);
        let wm_class = String::from(EscapedDesktopString(&spec.startup_wm_class));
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

struct EscapedDesktopString<'a>(&'a str);

impl From<EscapedDesktopString<'_>> for String {
    fn from(value: EscapedDesktopString<'_>) -> Self {
        let mut out = String::with_capacity(value.0.len());
        for (index, ch) in value.0.chars().enumerate() {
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
}

struct EscapedExecArg<'a>(&'a str);

impl From<EscapedExecArg<'_>> for String {
    fn from(value: EscapedExecArg<'_>) -> Self {
        let needs_quoting = value.0.is_empty()
            || value.0.chars().any(|ch| {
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
        let mut quoted = String::with_capacity(value.0.len() + 2);
        if needs_quoting {
            quoted.push('"');
            for ch in value.0.chars() {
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
            for ch in value.0.chars() {
                if ch == '%' {
                    quoted.push_str("%%");
                } else {
                    quoted.push(ch);
                }
            }
        }
        String::from(EscapedDesktopString(&quoted))
    }
}

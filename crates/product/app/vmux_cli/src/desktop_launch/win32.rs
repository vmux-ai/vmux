use std::path::PathBuf;

use super::{DEFAULT_URI_SCHEME, UniquePathVec, ValidatedSingleLine, ValidatedUriScheme};

pub const WINDOWS_URI_REGISTRY_ROOT: &str = r"HKCU\Software\Classes\vmux";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowsDesktopSearch {
    pub env_override: Option<String>,
    pub current_exe_dir: Option<PathBuf>,
    pub local_app_data: Option<String>,
    pub path_entries: Vec<PathBuf>,
}

impl From<&WindowsDesktopSearch> for Option<PathBuf> {
    fn from(search: &WindowsDesktopSearch) -> Self {
        let (cleaned, is_explicit) = search
            .env_override
            .as_deref()
            .and_then(|raw| Option::from(UnquotedWindowsPath(raw)))?;
        is_explicit.then(|| PathBuf::from(cleaned))
    }
}

impl From<&WindowsDesktopSearch> for Vec<PathBuf> {
    fn from(search: &WindowsDesktopSearch) -> Self {
        let mut paths = Vec::new();
        let mut out = UniquePathVec(&mut paths);
        if let Some((cleaned, is_explicit)) = search
            .env_override
            .as_deref()
            .and_then(|raw| Option::from(UnquotedWindowsPath(raw)))
        {
            if is_explicit {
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
            out.extend([dir.join("vmux_desktop.exe"), dir.join("Vmux.exe")]);
        }
        if let Some(local) = search
            .local_app_data
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            out.extend([
                PathBuf::from(WindowsJoinedPath(local, &["Programs", "Vmux", "Vmux.exe"])),
                PathBuf::from(WindowsJoinedPath(
                    local,
                    &["Programs", "Vmux", "vmux_desktop.exe"],
                )),
            ]);
        }
        for dir in &search.path_entries {
            if !dir.as_os_str().is_empty() {
                out.extend([dir.join("vmux_desktop.exe"), dir.join("Vmux.exe")]);
            }
        }
        paths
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

impl TryFrom<&str> for WindowsUriHandlerSpec {
    type Error = String;

    fn try_from(executable: &str) -> Result<Self, Self::Error> {
        Self::try_from((executable, DEFAULT_URI_SCHEME, "URL:Vmux Protocol"))
    }
}

impl TryFrom<(&str, &str, &str)> for WindowsUriHandlerSpec {
    type Error = String;

    fn try_from(
        (executable, scheme, display_name): (&str, &str, &str),
    ) -> Result<Self, Self::Error> {
        let executable = String::try_from(ValidatedSingleLine(executable, "executable path"))?;
        let scheme = String::try_from(ValidatedUriScheme(scheme))?;
        let display_name = String::try_from(ValidatedSingleLine(display_name, "display name"))?;
        Ok(Self {
            scheme,
            display_name,
            executable,
        })
    }
}

impl From<&WindowsUriHandlerSpec> for Vec<WindowsRegistryEntry> {
    fn from(spec: &WindowsUriHandlerSpec) -> Self {
        let root = format!(r"HKCU\Software\Classes\{}", spec.scheme);
        let quoted_exec = String::from(QuotedWindowsArg(&spec.executable));
        vec![
            WindowsRegistryEntry {
                key: root.clone(),
                value_name: None,
                value: spec.display_name.clone(),
            },
            WindowsRegistryEntry {
                key: root.clone(),
                value_name: Some("URL Protocol".to_string()),
                value: String::new(),
            },
            WindowsRegistryEntry {
                key: format!(r"{root}\DefaultIcon"),
                value_name: None,
                value: format!("{quoted_exec},0"),
            },
            WindowsRegistryEntry {
                key: format!(r"{root}\shell\open\command"),
                value_name: None,
                value: format!("{quoted_exec} \"%1\""),
            },
        ]
    }
}

impl From<&WindowsUriHandlerSpec> for String {
    fn from(spec: &WindowsUriHandlerSpec) -> Self {
        let root = format!(r"HKEY_CURRENT_USER\Software\Classes\{}", spec.scheme);
        let quoted_exec = String::from(QuotedWindowsArg(&spec.executable));
        let default_icon = format!("{quoted_exec},0");
        let command_line = format!("{quoted_exec} \"%1\"");
        let display = String::from(EscapedRegString(&spec.display_name));
        let icon = String::from(EscapedRegString(&default_icon));
        let command = String::from(EscapedRegString(&command_line));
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

struct UnquotedWindowsPath<'a>(&'a str);

impl<'a> From<UnquotedWindowsPath<'a>> for Option<(&'a str, bool)> {
    fn from(value: UnquotedWindowsPath<'a>) -> Self {
        let trimmed = value.0.trim();
        let unquoted = trimmed
            .strip_prefix('"')
            .and_then(|rest| rest.strip_suffix('"'))
            .unwrap_or(trimmed)
            .trim();
        if unquoted.is_empty() {
            return None;
        }
        let bytes = unquoted.as_bytes();
        let is_explicit = unquoted.contains('\\')
            || unquoted.contains('/')
            || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':');
        Some((unquoted, is_explicit))
    }
}

struct WindowsJoinedPath<'a>(&'a str, &'a [&'a str]);

impl From<WindowsJoinedPath<'_>> for PathBuf {
    fn from(WindowsJoinedPath(base, segments): WindowsJoinedPath<'_>) -> Self {
        let bytes = base.as_bytes();
        let windows_style = base.contains('\\')
            || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':');
        if windows_style {
            let mut joined = base.trim_end_matches(['\\', '/']).to_string();
            for segment in segments {
                joined.push('\\');
                joined.push_str(segment);
            }
            PathBuf::from(joined)
        } else {
            let mut path = PathBuf::from(base);
            for segment in segments {
                path.push(segment);
            }
            path
        }
    }
}

struct QuotedWindowsArg<'a>(&'a str);

impl From<QuotedWindowsArg<'_>> for String {
    fn from(value: QuotedWindowsArg<'_>) -> Self {
        let mut out = String::with_capacity(value.0.len() + 2);
        out.push('"');
        let mut backslashes = 0usize;
        for ch in value.0.chars() {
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
}

struct EscapedRegString<'a>(&'a str);

impl From<EscapedRegString<'_>> for String {
    fn from(value: EscapedRegString<'_>) -> Self {
        let mut out = String::with_capacity(value.0.len());
        for ch in value.0.chars() {
            match ch {
                '\\' => out.push_str(r"\\"),
                '"' => out.push_str(r#"\""#),
                _ => out.push(ch),
            }
        }
        out
    }
}

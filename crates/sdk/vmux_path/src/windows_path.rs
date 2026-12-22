use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowsPathKind {
    DriveAbsolute,
    DriveRelative,
    Unc,
    ExtendedLength,
    RootRelative,
    Relative,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowsPath<'a>(&'a str);

impl<'a> WindowsPath<'a> {
    pub const fn new(raw: &'a str) -> Self {
        Self(raw)
    }

    pub fn kind(self) -> WindowsPathKind {
        let raw = self.0;
        if raw.starts_with(r"\\?\") || raw.starts_with(r"\\.\") {
            return WindowsPathKind::ExtendedLength;
        }
        if Self::parse_unc_prefix(raw).is_some() {
            return WindowsPathKind::Unc;
        }
        let bytes = raw.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            return if bytes.get(2).is_some_and(|b| matches!(b, b'\\' | b'/')) {
                WindowsPathKind::DriveAbsolute
            } else {
                WindowsPathKind::DriveRelative
            };
        }
        if raw.starts_with('\\') {
            WindowsPathKind::RootRelative
        } else {
            WindowsPathKind::Relative
        }
    }

    pub fn is_windows_absolute(self) -> bool {
        matches!(
            self.kind(),
            WindowsPathKind::DriveAbsolute | WindowsPathKind::Unc | WindowsPathKind::ExtendedLength
        )
    }

    pub fn strip_extended_prefix(self) -> String {
        if let Some(rest) = self.0.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{rest}");
        }
        if let Some(rest) = self.0.strip_prefix(r"\\?\") {
            return rest.to_string();
        }
        self.0.to_string()
    }

    pub fn normalize_lexical(self) -> String {
        NormalizedWindowsPath::from(self).0
    }

    pub(crate) fn parse_unc_prefix(raw: &str) -> Option<(&str, &str, &str)> {
        let rest = raw.strip_prefix(r"\\").or_else(|| raw.strip_prefix("//"))?;
        if rest.starts_with("?\\") || rest.starts_with(".\\") || rest.starts_with(['\\', '/']) {
            return None;
        }
        let (server, after_server) = rest.split_once(['\\', '/'])?;
        if server.is_empty() {
            return None;
        }
        let (share, tail) = after_server
            .split_once(['\\', '/'])
            .unwrap_or((after_server, ""));
        (!share.is_empty()).then_some((server, share, tail))
    }
}

struct NormalizedWindowsPath(String);

impl From<WindowsPath<'_>> for NormalizedWindowsPath {
    fn from(path: WindowsPath<'_>) -> Self {
        let raw = path.0;
        let (prefix, rest, rooted) = match path.kind() {
            WindowsPathKind::ExtendedLength => return Self(raw.to_string()),
            WindowsPathKind::Unc => {
                let Some((server, share, tail)) = WindowsPath::parse_unc_prefix(raw) else {
                    return Self(raw.replace('/', r"\"));
                };
                (format!(r"\\{server}\{share}"), tail, true)
            }
            WindowsPathKind::DriveAbsolute => {
                let drive = raw.as_bytes()[0].to_ascii_uppercase() as char;
                (
                    format!(r"{drive}:\"),
                    raw.get(3..).unwrap_or_default(),
                    true,
                )
            }
            WindowsPathKind::DriveRelative => {
                let drive = raw.as_bytes()[0].to_ascii_uppercase() as char;
                (format!("{drive}:"), raw.get(2..).unwrap_or_default(), false)
            }
            WindowsPathKind::RootRelative => {
                (r"\".to_string(), raw.get(1..).unwrap_or_default(), true)
            }
            WindowsPathKind::Relative => (String::new(), raw, false),
        };
        let mut stack: Vec<&str> = Vec::new();
        for segment in rest.split(['\\', '/']) {
            match segment {
                "" | "." => {}
                ".." => match stack.last().copied() {
                    Some(prev) if prev != ".." => {
                        stack.pop();
                    }
                    _ if !rooted => stack.push(".."),
                    _ => {}
                },
                other => stack.push(other),
            }
        }
        let body = stack.join(r"\");
        let normalized = if prefix.is_empty() {
            body
        } else if body.is_empty() {
            prefix
        } else if prefix.ends_with('\\') || prefix.ends_with(':') {
            format!("{prefix}{body}")
        } else {
            format!(r"{prefix}\{body}")
        };
        Self(normalized)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowsPathValidator<'a>(&'a str);

impl<'a> WindowsPathValidator<'a> {
    pub const fn new(raw: &'a str) -> Self {
        Self(raw)
    }

    pub fn has_reserved_component(self) -> bool {
        let stripped = WindowsPath::new(self.0).strip_extended_prefix();
        let tail = match WindowsPath::new(&stripped).kind() {
            WindowsPathKind::DriveAbsolute => stripped.get(3..).unwrap_or_default(),
            WindowsPathKind::DriveRelative => stripped.get(2..).unwrap_or_default(),
            WindowsPathKind::Unc => WindowsPath::parse_unc_prefix(&stripped)
                .map(|(_, _, rest)| rest)
                .unwrap_or(&stripped),
            WindowsPathKind::RootRelative => stripped.get(1..).unwrap_or_default(),
            WindowsPathKind::ExtendedLength | WindowsPathKind::Relative => &stripped,
        };
        for component in tail.split(['\\', '/']) {
            if component.is_empty() || component == "." || component == ".." {
                continue;
            }
            if component.ends_with('.') || component.ends_with(' ') {
                return true;
            }
            let stem = component.split('.').next().unwrap_or(component);
            if Self::is_reserved_device_stem(stem) {
                return true;
            }
        }
        false
    }

    pub fn from_file_url_path(decoded: &str) -> Option<String> {
        if let Some(rest) = decoded.strip_prefix("//") {
            let candidate = format!(r"\\{}", rest.replace('/', r"\"));
            return WindowsPath::new(&candidate)
                .is_windows_absolute()
                .then_some(candidate);
        }
        let trimmed = decoded.strip_prefix('/').unwrap_or(decoded);
        let bytes = trimmed.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            let drive = bytes[0].to_ascii_uppercase() as char;
            if bytes.len() == 2 {
                return Some(format!(r"{drive}:\"));
            }
            if matches!(bytes[2], b'/' | b'\\') {
                let tail = trimmed.get(3..).unwrap_or_default().replace('/', r"\");
                return Some(format!(r"{drive}:\{tail}"));
            }
        }
        None
    }

    fn is_reserved_device_stem(stem: &str) -> bool {
        if stem.eq_ignore_ascii_case("CON")
            || stem.eq_ignore_ascii_case("PRN")
            || stem.eq_ignore_ascii_case("AUX")
            || stem.eq_ignore_ascii_case("NUL")
        {
            return true;
        }
        let bytes = stem.as_bytes();
        bytes.len() == 4
            && matches!(bytes[3], b'1'..=b'9')
            && (bytes[..3].eq_ignore_ascii_case(b"COM") || bytes[..3].eq_ignore_ascii_case(b"LPT"))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct WindowsPathExt<'a>(Option<&'a str>);

impl<'a> WindowsPathExt<'a> {
    const DEFAULT_EXTENSIONS: &'static [&'static str] = &[".COM", ".EXE", ".BAT", ".CMD"];

    pub const fn new(pathext: Option<&'a str>) -> Self {
        Self(pathext)
    }

    pub fn extensions(self) -> Vec<&'a str> {
        let mut exts = Vec::new();
        if let Some(raw) = self.0 {
            for item in raw.split(';') {
                let trimmed = item.trim();
                if trimmed.starts_with('.') && trimmed.len() > 1 {
                    exts.push(trimmed);
                }
            }
        }
        if exts.is_empty() {
            Self::DEFAULT_EXTENSIONS.to_vec()
        } else {
            exts
        }
    }

    pub fn matches_path(self, path: &Path) -> bool {
        let Some(ext) = path.extension().and_then(|value| value.to_str()) else {
            return false;
        };
        let dotted = format!(".{ext}");
        self.extensions()
            .into_iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(&dotted))
    }

    pub fn candidates(self, directory: &Path, command: &str) -> Vec<PathBuf> {
        let mut results = Vec::new();
        let direct = directory.join(command);
        let has_known_ext = self.matches_path(&direct);
        if has_known_ext || command.contains('.') {
            results.push(direct);
        }
        if !has_known_ext {
            for ext in self.extensions() {
                results.push(directory.join(format!("{command}{ext}")));
            }
        }
        results
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct WindowsHomeEnv<'a> {
    pub userprofile: Option<&'a str>,
    pub homedrive: Option<&'a str>,
    pub homepath: Option<&'a str>,
    pub home: Option<&'a str>,
}

impl WindowsHomeEnv<'_> {
    pub fn resolve(self) -> Option<PathBuf> {
        if let Some(profile) = self.userprofile.filter(|value| !value.trim().is_empty()) {
            return Some(PathBuf::from(profile));
        }
        if let (Some(drive), Some(path)) = (
            self.homedrive.filter(|value| !value.trim().is_empty()),
            self.homepath.filter(|value| !value.trim().is_empty()),
        ) {
            return Some(PathBuf::from(format!("{drive}{path}")));
        }
        self.home
            .filter(|value| !value.trim().is_empty())
            .map(PathBuf::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_drive_unc_extended_and_relative_windows_paths() {
        assert_eq!(
            WindowsPath::new(r"C:\Users\me\repo").kind(),
            WindowsPathKind::DriveAbsolute
        );
        assert_eq!(
            WindowsPath::new("d:/work/file.rs").kind(),
            WindowsPathKind::DriveAbsolute
        );
        assert_eq!(
            WindowsPath::new("C:relative/path").kind(),
            WindowsPathKind::DriveRelative
        );
        assert_eq!(
            WindowsPath::new(r"\\fileserver\share\dir").kind(),
            WindowsPathKind::Unc
        );
        assert_eq!(
            WindowsPath::new("//fileserver/share/dir").kind(),
            WindowsPathKind::Unc
        );
        assert_eq!(
            WindowsPath::new(r"\\?\C:\Users\me").kind(),
            WindowsPathKind::ExtendedLength
        );
        assert_eq!(
            WindowsPath::new(r"\Windows\System32").kind(),
            WindowsPathKind::RootRelative
        );
        assert_eq!(
            WindowsPath::new(r"src\lib.rs").kind(),
            WindowsPathKind::Relative
        );
        assert!(WindowsPath::new(r"C:\Users\me").is_windows_absolute());
        assert!(WindowsPath::new(r"\\server\share\a").is_windows_absolute());
        assert!(!WindowsPath::new(r"C:foo").is_windows_absolute());
        assert!(!WindowsPath::new(r"\foo").is_windows_absolute());
    }

    #[test]
    fn normalizes_separators_and_parent_traversal_within_drive_and_unc_roots() {
        assert_eq!(
            WindowsPath::new("c:/Users/me//docs/../repo/./src").normalize_lexical(),
            r"C:\Users\me\repo\src"
        );
        assert_eq!(
            WindowsPath::new(r"c:\..\..\Windows").normalize_lexical(),
            r"C:\Windows"
        );
        assert_eq!(
            WindowsPath::new(r"\\server\share\a\b\..\..\..\c").normalize_lexical(),
            r"\\server\share\c"
        );
        assert_eq!(WindowsPath::new("a/b/../c").normalize_lexical(), r"a\c");
        assert_eq!(WindowsPath::new(r"..\a\..\b").normalize_lexical(), r"..\b");
        assert_eq!(
            WindowsPath::new(r"\\?\C:\Users\me").strip_extended_prefix(),
            r"C:\Users\me"
        );
        assert_eq!(
            WindowsPath::new(r"\\?\UNC\server\share\file.txt").strip_extended_prefix(),
            r"\\server\share\file.txt"
        );
    }

    #[test]
    fn rejects_reserved_windows_device_names_and_trailing_dots_or_spaces() {
        for invalid in [
            r"C:\Users\me\CON",
            r"C:\Users\me\nul.txt",
            r"\\server\share\COM1.log",
            r"a\b\lpt9",
            r"C:\Users\me\trailing.",
            r"C:\Users\me\trailing ",
        ] {
            assert!(
                WindowsPathValidator::new(invalid).has_reserved_component(),
                "expected reserved rejection for {invalid}"
            );
        }
        for valid in [
            r"C:\Users\me\config.ron",
            r"C:\Users\me\console.rs",
            r"\\server\share\com10\file.txt",
            r"C:\Users\me\.vmux\settings.ron",
        ] {
            assert!(
                !WindowsPathValidator::new(valid).has_reserved_component(),
                "expected valid path for {valid}"
            );
        }
    }

    #[test]
    fn converts_file_urls_to_windows_drive_and_unc_paths() {
        assert_eq!(
            WindowsPathValidator::from_file_url_path("/c:/Users/me/src/main.rs").as_deref(),
            Some(r"C:\Users\me\src\main.rs")
        );
        assert_eq!(
            WindowsPathValidator::from_file_url_path("//fileserver/share/a b.rs").as_deref(),
            Some(r"\\fileserver\share\a b.rs")
        );
        assert_eq!(
            WindowsPathValidator::from_file_url_path("/Users/me/a.rs"),
            None
        );
    }

    #[test]
    fn resolves_windows_pathext_candidates_and_home_env() {
        let pathext = WindowsPathExt::new(Some(".EXE;.CMD;.BAT"));
        assert!(pathext.matches_path(Path::new(r"C:\tools\git.exe")));
        assert!(pathext.matches_path(Path::new(r"C:\tools\gh.CMD")));
        assert!(!pathext.matches_path(Path::new(r"C:\tools\README.md")));

        let candidates = pathext.candidates(Path::new(r"C:\tools"), "gh");
        assert_eq!(
            candidates,
            vec![
                PathBuf::from(r"C:\tools").join("gh.EXE"),
                PathBuf::from(r"C:\tools").join("gh.CMD"),
                PathBuf::from(r"C:\tools").join("gh.BAT"),
            ]
        );
        let explicit = pathext.candidates(Path::new(r"C:\tools"), "gh.exe");
        assert_eq!(explicit, vec![PathBuf::from(r"C:\tools").join("gh.exe")]);

        assert_eq!(
            WindowsHomeEnv {
                userprofile: Some(r"C:\Users\alice"),
                homedrive: Some("D:"),
                homepath: Some(r"\Ignored"),
                home: Some("/ignored"),
            }
            .resolve(),
            Some(PathBuf::from(r"C:\Users\alice"))
        );
        assert_eq!(
            WindowsHomeEnv {
                userprofile: None,
                homedrive: Some("C:"),
                homepath: Some(r"\Users\bob"),
                home: None,
            }
            .resolve(),
            Some(PathBuf::from(r"C:\Users\bob"))
        );
        assert_eq!(
            WindowsHomeEnv {
                userprofile: Some(""),
                homedrive: None,
                homepath: None,
                home: Some(r"C:\Users\carol"),
            }
            .resolve(),
            Some(PathBuf::from(r"C:\Users\carol"))
        );
    }
}

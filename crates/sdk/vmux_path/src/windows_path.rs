use std::path::{Path, PathBuf};

use crate::platform::{IsExecutable, WindowsExecutableLookup};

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
pub struct WindowsPath<'a>(pub &'a str);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowsAbsolute(pub bool);

impl From<WindowsPath<'_>> for WindowsAbsolute {
    fn from(path: WindowsPath<'_>) -> Self {
        Self(matches!(
            WindowsPathKind::from(path),
            WindowsPathKind::DriveAbsolute | WindowsPathKind::Unc | WindowsPathKind::ExtendedLength
        ))
    }
}

struct UncPrefix<'a> {
    #[cfg(test)]
    server: &'a str,
    #[cfg(test)]
    share: &'a str,
    tail: &'a str,
}

impl<'a> TryFrom<&'a str> for UncPrefix<'a> {
    type Error = ();

    fn try_from(raw: &'a str) -> Result<Self, Self::Error> {
        let rest = raw
            .strip_prefix(r"\\")
            .or_else(|| raw.strip_prefix("//"))
            .ok_or(())?;
        if rest.starts_with("?\\") || rest.starts_with(".\\") || rest.starts_with(['\\', '/']) {
            return Err(());
        }
        let (server, after_server) = rest.split_once(['\\', '/']).ok_or(())?;
        if server.is_empty() {
            return Err(());
        }
        let (share, tail) = after_server
            .split_once(['\\', '/'])
            .unwrap_or((after_server, ""));
        if share.is_empty() {
            return Err(());
        }
        Ok(Self {
            #[cfg(test)]
            server,
            #[cfg(test)]
            share,
            tail,
        })
    }
}

impl From<WindowsPath<'_>> for WindowsPathKind {
    fn from(path: WindowsPath<'_>) -> Self {
        let raw = path.0;
        if raw.starts_with(r"\\?\") || raw.starts_with(r"\\.\") {
            return Self::ExtendedLength;
        }
        if UncPrefix::try_from(raw).is_ok() {
            return Self::Unc;
        }
        let bytes = raw.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            return if bytes.get(2).is_some_and(|b| matches!(b, b'\\' | b'/')) {
                Self::DriveAbsolute
            } else {
                Self::DriveRelative
            };
        }
        if raw.starts_with('\\') {
            Self::RootRelative
        } else {
            Self::Relative
        }
    }
}

#[cfg(test)]
struct StrippedWindowsPath(String);

#[cfg(test)]
impl From<WindowsPath<'_>> for StrippedWindowsPath {
    fn from(path: WindowsPath<'_>) -> Self {
        if let Some(rest) = path.0.strip_prefix(r"\\?\UNC\") {
            return Self(format!(r"\\{rest}"));
        }
        if let Some(rest) = path.0.strip_prefix(r"\\?\") {
            return Self(rest.to_string());
        }
        Self(path.0.to_string())
    }
}

#[cfg(test)]
struct NormalizedWindowsPath(String);

#[cfg(test)]
impl From<WindowsPath<'_>> for NormalizedWindowsPath {
    fn from(path: WindowsPath<'_>) -> Self {
        let raw = path.0;
        let (prefix, rest, rooted) = match WindowsPathKind::from(path) {
            WindowsPathKind::ExtendedLength => return Self(raw.to_string()),
            WindowsPathKind::Unc => {
                let Ok(unc) = UncPrefix::try_from(raw) else {
                    return Self(raw.replace('/', r"\"));
                };
                (format!(r"\\{}\{}", unc.server, unc.share), unc.tail, true)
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
pub struct WindowsPathValidator<'a>(pub &'a str);

impl From<WindowsPathValidator<'_>> for bool {
    fn from(validator: WindowsPathValidator<'_>) -> Self {
        let stripped = if let Some(rest) = validator.0.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{rest}")
        } else if let Some(rest) = validator.0.strip_prefix(r"\\?\") {
            rest.to_string()
        } else {
            validator.0.to_string()
        };
        let tail = match WindowsPathKind::from(WindowsPath(&stripped)) {
            WindowsPathKind::DriveAbsolute => stripped.get(3..).unwrap_or_default(),
            WindowsPathKind::DriveRelative => stripped.get(2..).unwrap_or_default(),
            WindowsPathKind::Unc => UncPrefix::try_from(stripped.as_str())
                .map(|unc| unc.tail)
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
            let stem_bytes = stem.as_bytes();
            let reserved = stem.eq_ignore_ascii_case("CON")
                || stem.eq_ignore_ascii_case("PRN")
                || stem.eq_ignore_ascii_case("AUX")
                || stem.eq_ignore_ascii_case("NUL")
                || (stem_bytes.len() == 4
                    && matches!(stem_bytes[3], b'1'..=b'9')
                    && (stem_bytes[..3].eq_ignore_ascii_case(b"COM")
                        || stem_bytes[..3].eq_ignore_ascii_case(b"LPT")));
            if reserved {
                return true;
            }
        }
        false
    }
}

impl From<WindowsPathValidator<'_>> for Option<String> {
    fn from(validator: WindowsPathValidator<'_>) -> Self {
        let decoded = validator.0;
        if let Some(rest) = decoded.strip_prefix("//") {
            let candidate = format!(r"\\{}", rest.replace('/', r"\"));
            return WindowsAbsolute::from(WindowsPath(&candidate))
                .0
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
}

#[derive(Clone, Copy, Debug)]
pub struct WindowsPathExt<'a>(pub Option<&'a str>);

impl WindowsPathExt<'_> {
    const DEFAULT_EXTENSIONS: &'static [&'static str] = &[".COM", ".EXE", ".BAT", ".CMD"];
}

impl From<(WindowsPathExt<'_>, &Path)> for IsExecutable {
    fn from((pathext, path): (WindowsPathExt<'_>, &Path)) -> Self {
        let Some(ext) = path.extension().and_then(|value| value.to_str()) else {
            return Self(false);
        };
        let dotted = format!(".{ext}");
        Self(
            Vec::from(pathext)
                .into_iter()
                .any(|candidate| candidate.eq_ignore_ascii_case(&dotted)),
        )
    }
}

impl From<WindowsExecutableLookup<'_>> for Vec<PathBuf> {
    fn from(
        WindowsExecutableLookup(pathext, directory, command): WindowsExecutableLookup<'_>,
    ) -> Self {
        let mut results = Self::new();
        let direct = directory.join(command);
        let has_known_ext = IsExecutable::from((pathext, direct.as_path())).0;
        if has_known_ext || command.contains('.') {
            results.push(direct);
        }
        if !has_known_ext {
            for ext in Vec::from(pathext) {
                results.push(directory.join(format!("{command}{ext}")));
            }
        }
        results
    }
}

impl<'a> From<WindowsPathExt<'a>> for Vec<&'a str> {
    fn from(pathext: WindowsPathExt<'a>) -> Self {
        let mut exts = Self::new();
        if let Some(raw) = pathext.0 {
            for item in raw.split(';') {
                let trimmed = item.trim();
                if trimmed.starts_with('.') && trimmed.len() > 1 {
                    exts.push(trimmed);
                }
            }
        }
        if exts.is_empty() {
            WindowsPathExt::DEFAULT_EXTENSIONS.to_vec()
        } else {
            exts
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct WindowsHomeEnv<'a> {
    pub userprofile: Option<&'a str>,
    pub homedrive: Option<&'a str>,
    pub homepath: Option<&'a str>,
    pub home: Option<&'a str>,
}

impl From<WindowsHomeEnv<'_>> for Option<PathBuf> {
    fn from(env: WindowsHomeEnv<'_>) -> Self {
        if let Some(profile) = env.userprofile.filter(|value| !value.trim().is_empty()) {
            return Some(PathBuf::from(profile));
        }
        if let (Some(drive), Some(path)) = (
            env.homedrive.filter(|value| !value.trim().is_empty()),
            env.homepath.filter(|value| !value.trim().is_empty()),
        ) {
            return Some(PathBuf::from(format!("{drive}{path}")));
        }
        env.home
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
            WindowsPathKind::from(WindowsPath(r"C:\Users\me\repo")),
            WindowsPathKind::DriveAbsolute
        );
        assert_eq!(
            WindowsPathKind::from(WindowsPath("d:/work/file.rs")),
            WindowsPathKind::DriveAbsolute
        );
        assert_eq!(
            WindowsPathKind::from(WindowsPath("C:relative/path")),
            WindowsPathKind::DriveRelative
        );
        assert_eq!(
            WindowsPathKind::from(WindowsPath(r"\\fileserver\share\dir")),
            WindowsPathKind::Unc
        );
        assert_eq!(
            WindowsPathKind::from(WindowsPath("//fileserver/share/dir")),
            WindowsPathKind::Unc
        );
        assert_eq!(
            WindowsPathKind::from(WindowsPath(r"\\?\C:\Users\me")),
            WindowsPathKind::ExtendedLength
        );
        assert_eq!(
            WindowsPathKind::from(WindowsPath(r"\Windows\System32")),
            WindowsPathKind::RootRelative
        );
        assert_eq!(
            WindowsPathKind::from(WindowsPath(r"src\lib.rs")),
            WindowsPathKind::Relative
        );
        assert!(WindowsAbsolute::from(WindowsPath(r"C:\Users\me")).0);
        assert!(WindowsAbsolute::from(WindowsPath(r"\\server\share\a")).0);
        assert!(!WindowsAbsolute::from(WindowsPath(r"C:foo")).0);
        assert!(!WindowsAbsolute::from(WindowsPath(r"\foo")).0);
    }

    #[test]
    fn normalizes_separators_and_parent_traversal_within_drive_and_unc_roots() {
        assert_eq!(
            NormalizedWindowsPath::from(WindowsPath("c:/Users/me//docs/../repo/./src")).0,
            r"C:\Users\me\repo\src"
        );
        assert_eq!(
            NormalizedWindowsPath::from(WindowsPath(r"c:\..\..\Windows")).0,
            r"C:\Windows"
        );
        assert_eq!(
            NormalizedWindowsPath::from(WindowsPath(r"\\server\share\a\b\..\..\..\c")).0,
            r"\\server\share\c"
        );
        assert_eq!(
            NormalizedWindowsPath::from(WindowsPath("a/b/../c")).0,
            r"a\c"
        );
        assert_eq!(
            NormalizedWindowsPath::from(WindowsPath(r"..\a\..\b")).0,
            r"..\b"
        );
        assert_eq!(
            StrippedWindowsPath::from(WindowsPath(r"\\?\C:\Users\me")).0,
            r"C:\Users\me"
        );
        assert_eq!(
            StrippedWindowsPath::from(WindowsPath(r"\\?\UNC\server\share\file.txt")).0,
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
                bool::from(WindowsPathValidator(invalid)),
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
                !bool::from(WindowsPathValidator(valid)),
                "expected valid path for {valid}"
            );
        }
    }

    #[test]
    fn converts_file_urls_to_windows_drive_and_unc_paths() {
        assert_eq!(
            Option::<String>::from(WindowsPathValidator("/c:/Users/me/src/main.rs")).as_deref(),
            Some(r"C:\Users\me\src\main.rs")
        );
        assert_eq!(
            Option::<String>::from(WindowsPathValidator("//fileserver/share/a b.rs")).as_deref(),
            Some(r"\\fileserver\share\a b.rs")
        );
        assert_eq!(
            Option::<String>::from(WindowsPathValidator("/Users/me/a.rs")),
            None
        );
    }

    #[test]
    fn resolves_windows_pathext_candidates_and_home_env() {
        let pathext = WindowsPathExt(Some(".EXE;.CMD;.BAT"));
        assert!(IsExecutable::from((pathext, Path::new(r"C:\tools\git.exe"))).0);
        assert!(IsExecutable::from((pathext, Path::new(r"C:\tools\gh.CMD"))).0);
        assert!(!IsExecutable::from((pathext, Path::new(r"C:\tools\README.md"))).0);

        let candidates = Vec::<PathBuf>::from(WindowsExecutableLookup(
            pathext,
            Path::new(r"C:\tools"),
            "gh",
        ));
        assert_eq!(
            candidates,
            vec![
                PathBuf::from(r"C:\tools").join("gh.EXE"),
                PathBuf::from(r"C:\tools").join("gh.CMD"),
                PathBuf::from(r"C:\tools").join("gh.BAT"),
            ]
        );
        let explicit = Vec::<PathBuf>::from(WindowsExecutableLookup(
            pathext,
            Path::new(r"C:\tools"),
            "gh.exe",
        ));
        assert_eq!(explicit, vec![PathBuf::from(r"C:\tools").join("gh.exe")]);

        assert_eq!(
            Option::<PathBuf>::from(WindowsHomeEnv {
                userprofile: Some(r"C:\Users\alice"),
                homedrive: Some("D:"),
                homepath: Some(r"\Ignored"),
                home: Some("/ignored"),
            }),
            Some(PathBuf::from(r"C:\Users\alice"))
        );
        assert_eq!(
            Option::<PathBuf>::from(WindowsHomeEnv {
                userprofile: None,
                homedrive: Some("C:"),
                homepath: Some(r"\Users\bob"),
                home: None,
            }),
            Some(PathBuf::from(r"C:\Users\bob"))
        );
        assert_eq!(
            Option::<PathBuf>::from(WindowsHomeEnv {
                userprofile: Some(""),
                homedrive: None,
                homepath: None,
                home: Some(r"C:\Users\carol"),
            }),
            Some(PathBuf::from(r"C:\Users\carol"))
        );
    }
}

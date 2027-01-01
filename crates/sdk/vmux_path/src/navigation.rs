use crate::windows_path::{WindowsAbsolute, WindowsPath};

const RESERVED_SCHEMES: &[&str] = &[
    "http",
    "https",
    "ws",
    "wss",
    "ftp",
    "file",
    "git",
    "data",
    "mailto",
    "about",
    "blob",
    "javascript",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NavigationText<'a>(pub &'a str);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoopbackHost<'a>(pub &'a str);

impl From<LoopbackHost<'_>> for bool {
    fn from(LoopbackHost(authority): LoopbackHost<'_>) -> Self {
        let host = if let Some(rest) = authority.strip_prefix('[') {
            rest.split_once(']').map(|(ip, _)| ip).unwrap_or("")
        } else {
            authority
                .split_once(':')
                .map(|(h, _)| h)
                .unwrap_or(authority)
        };
        host.eq_ignore_ascii_case("localhost")
            || host
                .rsplit_once('.')
                .is_some_and(|(_, tld)| tld.eq_ignore_ascii_case("localhost"))
            || host == "127.0.0.1"
            || host == "::1"
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NavigationAnalysis {
    pub native_root: Option<&'static str>,
    pub is_data_uri: bool,
    pub looks_like_url: bool,
    pub looks_like_path: bool,
}

impl From<NavigationText<'_>> for NavigationAnalysis {
    fn from(NavigationText(raw): NavigationText<'_>) -> Self {
        let trimmed = raw.trim();
        let native_root = trimmed
            .split(['?', '#'])
            .next()
            .map(|root| root.trim_end_matches('/'))
            .and_then(|root| {
                if root.eq_ignore_ascii_case("file:") {
                    return Some("file://");
                }
                if root.eq_ignore_ascii_case("git:") {
                    return Some("git://");
                }
                let (scheme, host) = root.split_once("://")?;
                let mut bytes = scheme.bytes();
                let valid_scheme = bytes.next().is_some_and(|byte| byte.is_ascii_alphabetic())
                    && bytes.all(|byte| {
                        byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.')
                    })
                    && !RESERVED_SCHEMES
                        .iter()
                        .any(|reserved| reserved.eq_ignore_ascii_case(scheme));
                if !valid_scheme {
                    return None;
                }
                if host.eq_ignore_ascii_case("files") {
                    return Some("file://");
                }
                if host.eq_ignore_ascii_case("git") {
                    return Some("git://");
                }
                None
            });

        let is_data_uri = raw
            .get(..5)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("data:"));
        let trimmed_is_data_uri = trimmed
            .get(..5)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("data:"));
        let trimmed_path_prefix = trimmed.starts_with('/')
            || trimmed.starts_with("~/")
            || trimmed.starts_with("./")
            || trimmed.starts_with("../")
            || trimmed.starts_with(r"~\")
            || trimmed.starts_with(r".\")
            || trimmed.starts_with(r"..\")
            || WindowsAbsolute::from(WindowsPath(trimmed)).0;

        let looks_like_url = if trimmed_is_data_uri {
            true
        } else if trimmed.chars().any(char::is_whitespace) || trimmed_path_prefix {
            false
        } else if trimmed.contains("://") {
            true
        } else {
            let before_slash = trimmed.split('/').next().unwrap_or(trimmed);
            before_slash.contains('.') || bool::from(LoopbackHost(before_slash))
        };

        let looks_like_path = !looks_like_url
            && (raw.starts_with('/')
                || raw.starts_with("~/")
                || raw.starts_with("./")
                || raw.starts_with("../")
                || raw.starts_with(r"~\")
                || raw.starts_with(r".\")
                || raw.starts_with(r"..\")
                || WindowsAbsolute::from(WindowsPath(raw)).0
                || ((raw.contains('/') || raw.contains('\\')) && !raw.contains(' ')));

        Self {
            native_root,
            is_data_uri,
            looks_like_url,
            looks_like_path,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_root_aliases_do_not_rewrite_file_or_repository_locations() {
        for (input, expected) in [
            ("file://", Some("file://")),
            ("file:///", Some("file://")),
            ("vmux://files/", Some("file://")),
            ("app://files/", Some("file://")),
            ("git://", Some("git://")),
            ("vmux://git/", Some("git://")),
            ("app://git/", Some("git://")),
            ("https://files/", None),
            ("http://git/", None),
            ("file:///tmp/README.md", None),
            ("git:///tmp/repo?view=commits", None),
            ("vmux://settings/", None),
        ] {
            assert_eq!(
                NavigationAnalysis::from(NavigationText(input)).native_root,
                expected,
                "{input}"
            );
        }
    }

    #[test]
    fn windows_drive_unc_and_backslash_paths_are_paths_not_urls() {
        for path in [
            r"C:\Users\me\repo\main.rs",
            "C:/Users/me/repo/main.rs",
            r"\\fileserver\share\notes.md",
            r".\src\lib.rs",
            r"..\other\file.txt",
        ] {
            let nav = NavigationAnalysis::from(NavigationText(path));
            assert!(!nav.looks_like_url, "should not look like url: {path}");
            assert!(nav.looks_like_path, "should look like path: {path}");
        }
    }
}

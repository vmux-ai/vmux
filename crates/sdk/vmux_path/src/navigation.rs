use crate::windows_path::WindowsPath;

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
    "chrome",
    "javascript",
];

#[derive(Clone, Copy, Debug)]
pub struct NavigationText<'a>(&'a str);

impl<'a> NavigationText<'a> {
    pub const fn new(value: &'a str) -> Self {
        Self(value)
    }

    pub fn native_root(self) -> Option<&'static str> {
        let root = self
            .0
            .trim()
            .split(['?', '#'])
            .next()?
            .trim_end_matches('/');
        if root.eq_ignore_ascii_case("file:") {
            return Some("file://");
        }
        if root.eq_ignore_ascii_case("git:") {
            return Some("git://");
        }
        let (scheme, host) = root.split_once("://")?;
        let mut bytes = scheme.bytes();
        let valid_scheme = bytes.next().is_some_and(|byte| byte.is_ascii_alphabetic())
            && bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
            && !RESERVED_SCHEMES.contains(&scheme.to_ascii_lowercase().as_str());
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
    }

    pub fn is_data_uri(self) -> bool {
        self.0
            .get(..5)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("data:"))
    }

    pub fn looks_like_url(self) -> bool {
        let value = self.0.trim();
        if Self::new(value).is_data_uri() {
            return true;
        }
        if value.chars().any(char::is_whitespace)
            || value.starts_with('/')
            || value.starts_with("~/")
            || value.starts_with("./")
            || value.starts_with("../")
            || value.starts_with(r"~\")
            || value.starts_with(r".\")
            || value.starts_with(r"..\")
            || WindowsPath::new(value).is_windows_absolute()
        {
            return false;
        }
        if value.contains("://") {
            return true;
        }
        let before_slash = value.split('/').next().unwrap_or(value);
        before_slash.contains('.') || Self::is_loopback_host(before_slash)
    }

    pub fn is_loopback_host(authority: &str) -> bool {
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

    pub fn looks_like_path(self) -> bool {
        if self.looks_like_url() {
            return false;
        }
        let value = self.0;
        value.starts_with('/')
            || value.starts_with("~/")
            || value.starts_with("./")
            || value.starts_with("../")
            || value.starts_with(r"~\")
            || value.starts_with(r".\")
            || value.starts_with(r"..\")
            || WindowsPath::new(value).is_windows_absolute()
            || ((value.contains('/') || value.contains('\\')) && !value.contains(' '))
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
                NavigationText::new(input).native_root(),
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
            let nav = NavigationText::new(path);
            assert!(!nav.looks_like_url(), "should not look like url: {path}");
            assert!(nav.looks_like_path(), "should look like path: {path}");
        }
    }
}

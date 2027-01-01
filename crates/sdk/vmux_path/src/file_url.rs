use std::path::{Path, PathBuf};

use crate::platform::FileUrlPath;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileUrl<'a>(pub &'a str);

impl<'a> TryFrom<&'a str> for FileUrl<'a> {
    type Error = ();

    fn try_from(url: &'a str) -> Result<Self, Self::Error> {
        let rest = url
            .strip_prefix("file://")
            .or_else(|| url.strip_prefix("FILE://"))
            .ok_or(())?;
        Ok(Self(rest))
    }
}

impl<'a> TryFrom<&'a String> for FileUrl<'a> {
    type Error = ();

    fn try_from(url: &'a String) -> Result<Self, Self::Error> {
        Self::try_from(url.as_str())
    }
}

impl TryFrom<FileUrl<'_>> for PathBuf {
    type Error = ();

    fn try_from(url: FileUrl<'_>) -> Result<Self, Self::Error> {
        let rest = url.0.split(['?', '#']).next().unwrap_or_default();
        let rest = match rest.strip_prefix("localhost") {
            Some(after) if after.is_empty() || after.starts_with('/') => after,
            _ => rest,
        };
        if rest.is_empty() {
            return Err(());
        }
        let raw = match rest.starts_with('/') {
            true => rest.to_string(),
            false => format!("/{rest}"),
        };
        let decoded = percent_encoding::percent_decode_str(&raw)
            .decode_utf8()
            .map_err(|_| ())?;
        FileUrlPath::from(decoded.as_ref()).0.ok_or(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileUrlLocation<'a>(
    pub &'a Path,
    pub Option<u32>,
    pub Option<u32>,
    pub Option<u32>,
);

impl<'a> From<&'a Path> for FileUrlLocation<'a> {
    fn from(path: &'a Path) -> Self {
        Self(path, None, None, None)
    }
}

impl From<FileUrlLocation<'_>> for String {
    fn from(FileUrlLocation(path, line, col, end_col): FileUrlLocation<'_>) -> Self {
        let mut url = url::Url::from_file_path(path)
            .map(|url| url.to_string())
            .unwrap_or_else(|_| format!("file://{}", path.to_string_lossy()));
        if let Some(line) = line {
            url.push_str(&format!("#L{line}"));
            if let (Some(col), Some(end_col)) = (col, end_col) {
                url.push_str(&format!(":{col}-{end_col}"));
            }
        }
        url
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_url_names_the_path_after_the_scheme() {
        assert_eq!(
            FileUrl::try_from("file:///Users/me/src/main.rs")
                .and_then(PathBuf::try_from)
                .ok(),
            Some(PathBuf::from("/Users/me/src/main.rs"))
        );
        assert_eq!(
            FileUrl::try_from("file:///")
                .and_then(PathBuf::try_from)
                .ok(),
            Some(PathBuf::from("/"))
        );
    }

    #[test]
    fn a_file_url_is_percent_decoded_and_stripped_of_query_and_fragment() {
        assert_eq!(
            FileUrl::try_from("file:///Users/me/a%20b.rs")
                .and_then(PathBuf::try_from)
                .ok(),
            Some(PathBuf::from("/Users/me/a b.rs"))
        );
        assert_eq!(
            FileUrl::try_from("file:///Users/me/a.rs?vmux-raw=1#L3")
                .and_then(PathBuf::try_from)
                .ok(),
            Some(PathBuf::from("/Users/me/a.rs"))
        );
    }

    #[test]
    fn a_file_url_never_reads_its_first_segment_as_a_host() {
        assert_eq!(
            FileUrl::try_from("file://Users/me/a.rs")
                .and_then(PathBuf::try_from)
                .ok(),
            Some(PathBuf::from("/Users/me/a.rs"))
        );
        assert_eq!(
            FileUrl::try_from("file://localhost/Users/me/a.rs")
                .and_then(PathBuf::try_from)
                .ok(),
            Some(PathBuf::from("/Users/me/a.rs"))
        );
        assert_eq!(
            FileUrl::try_from("file://localhost-notes/a.rs")
                .and_then(PathBuf::try_from)
                .ok(),
            Some(PathBuf::from("/localhost-notes/a.rs"))
        );
        assert_eq!(
            FileUrl::try_from("file://localhost?foo=1")
                .and_then(PathBuf::try_from)
                .ok(),
            None
        );
        assert_eq!(
            FileUrl::try_from("file://localhost#L1")
                .and_then(PathBuf::try_from)
                .ok(),
            None
        );
        assert_eq!(
            FileUrl::try_from("file://localhost")
                .and_then(PathBuf::try_from)
                .ok(),
            None
        );
        assert_eq!(
            FileUrl::try_from("file://localhost/Users/me/a.rs?foo=1#L1")
                .and_then(PathBuf::try_from)
                .ok(),
            Some(PathBuf::from("/Users/me/a.rs"))
        );
    }

    #[test]
    fn another_scheme_is_not_a_file_url() {
        assert!(FileUrl::try_from("vmux://terminal/").is_err());
        assert!(FileUrl::try_from("https://example.com/a.rs").is_err());
    }
}

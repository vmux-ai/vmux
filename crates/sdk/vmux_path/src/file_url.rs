use std::path::Path;
use std::path::PathBuf;

pub struct FileUrl<'a>(&'a str);

impl<'a> FileUrl<'a> {
    pub fn parse(url: &'a str) -> Option<Self> {
        let rest = url
            .strip_prefix("file://")
            .or_else(|| url.strip_prefix("FILE://"))?;
        Some(Self(rest))
    }

    pub fn path(&self) -> Option<PathBuf> {
        let rest = self.0.split(['?', '#']).next().unwrap_or_default();
        let rest = match rest.strip_prefix("localhost") {
            Some(after) if after.is_empty() || after.starts_with('/') => after,
            _ => rest,
        };
        if rest.is_empty() {
            return None;
        }
        let raw = match rest.starts_with('/') {
            true => rest.to_string(),
            false => format!("/{rest}"),
        };
        let decoded = percent_encoding::percent_decode_str(&raw)
            .decode_utf8()
            .ok()?;
        let path = PathBuf::from(decoded.as_ref());
        path.is_absolute().then_some(path)
    }

    pub fn from_path(
        path: &Path,
        line: Option<u32>,
        col: Option<u32>,
        end_col: Option<u32>,
    ) -> String {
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
            FileUrl::parse("file:///Users/me/src/main.rs").and_then(|url| url.path()),
            Some(PathBuf::from("/Users/me/src/main.rs"))
        );
        assert_eq!(
            FileUrl::parse("file:///").and_then(|url| url.path()),
            Some(PathBuf::from("/"))
        );
    }

    #[test]
    fn a_file_url_is_percent_decoded_and_stripped_of_query_and_fragment() {
        assert_eq!(
            FileUrl::parse("file:///Users/me/a%20b.rs").and_then(|url| url.path()),
            Some(PathBuf::from("/Users/me/a b.rs"))
        );
        assert_eq!(
            FileUrl::parse("file:///Users/me/a.rs?vmux-raw=1#L3").and_then(|url| url.path()),
            Some(PathBuf::from("/Users/me/a.rs"))
        );
    }

    #[test]
    fn a_file_url_never_reads_its_first_segment_as_a_host() {
        assert_eq!(
            FileUrl::parse("file://Users/me/a.rs").and_then(|url| url.path()),
            Some(PathBuf::from("/Users/me/a.rs"))
        );
        assert_eq!(
            FileUrl::parse("file://localhost/Users/me/a.rs").and_then(|url| url.path()),
            Some(PathBuf::from("/Users/me/a.rs"))
        );
        assert_eq!(
            FileUrl::parse("file://localhost-notes/a.rs").and_then(|url| url.path()),
            Some(PathBuf::from("/localhost-notes/a.rs"))
        );
        assert_eq!(
            FileUrl::parse("file://localhost?foo=1").and_then(|url| url.path()),
            None
        );
        assert_eq!(
            FileUrl::parse("file://localhost#L1").and_then(|url| url.path()),
            None
        );
        assert_eq!(
            FileUrl::parse("file://localhost").and_then(|url| url.path()),
            None
        );
        assert_eq!(
            FileUrl::parse("file://localhost/Users/me/a.rs?foo=1#L1").and_then(|url| url.path()),
            Some(PathBuf::from("/Users/me/a.rs"))
        );
    }

    #[test]
    fn another_scheme_is_not_a_file_url() {
        assert!(FileUrl::parse("vmux://terminal/").is_none());
        assert!(FileUrl::parse("https://example.com/a.rs").is_none());
    }
}

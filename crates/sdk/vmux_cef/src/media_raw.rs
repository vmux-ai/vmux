#[cfg(feature = "browser-process")]
use std::collections::{HashSet, VecDeque};
#[cfg(feature = "browser-process")]
use std::fs::File;
use std::path::{Path, PathBuf};

#[cfg(feature = "browser-process")]
const MAX_MEDIA_ALLOWLIST_PATHS: usize = 4096;

#[cfg(feature = "browser-process")]
#[derive(Default, Debug, Clone, bevy_ecs::prelude::Resource)]
pub struct MediaAllowlistPermissions {
    paths: HashSet<PathBuf>,
    order: VecDeque<PathBuf>,
}

#[cfg(feature = "browser-process")]
impl MediaAllowlistPermissions {
    pub fn replace_all(&mut self, paths: HashSet<PathBuf>) {
        self.paths.clear();
        self.order.clear();
        for path in paths {
            let canon = crate::storage::canonicalize_or_self(&path);
            if self.paths.insert(canon.clone()) {
                self.order.push_back(canon);
                if self.order.len() > MAX_MEDIA_ALLOWLIST_PATHS
                    && let Some(evicted) = self.order.pop_front()
                {
                    self.paths.remove(&evicted);
                }
            }
        }
    }

    pub fn clear(&mut self) {
        self.paths.clear();
        self.order.clear();
    }

    pub fn contains(&self, path: &Path) -> bool {
        let canon = crate::storage::canonicalize_or_self(path);
        self.paths.contains(&canon)
    }
}

#[cfg(feature = "browser-process")]
pub struct RawMediaResponse {
    pub status: u32,
    pub headers: Vec<(String, String)>,
    pub mime: String,
    pub file: Option<File>,
    pub len: usize,
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_decode_path(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(a), Some(b)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push(a * 16 + b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn raw_media_request(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    let (path_part, query) = rest.split_once('?')?;
    let query = query.split('#').next().unwrap_or(query);
    if !query.split('&').any(|kv| kv == "vmux-raw=1") {
        return None;
    }
    let path = PathBuf::from(percent_decode_path(path_part));
    path.is_absolute().then_some(path)
}

pub fn raw_media_mime(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "svg" => "image/svg+xml",
        "mp4" | "m4v" | "mov" => "video/mp4",
        "webm" => "video/webm",
        "ogv" => "video/ogg",
        "mp3" => "audio/mpeg",
        "m4a" | "aac" => "audio/mp4",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "ogg" | "opus" => "audio/ogg",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

pub fn cors_headers() -> Vec<(String, String)> {
    vec![
        ("Access-Control-Allow-Origin".to_string(), "*".to_string()),
        ("Access-Control-Allow-Methods".to_string(), "*".to_string()),
        ("Access-Control-Allow-Headers".to_string(), "*".to_string()),
    ]
}

#[cfg(feature = "browser-process")]
pub fn denied_raw_media_response(status: u32, mime: &str) -> RawMediaResponse {
    RawMediaResponse {
        status,
        headers: cors_headers(),
        mime: mime.to_string(),
        file: None,
        len: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_marker_detected_and_decoded() {
        assert_eq!(
            raw_media_request("file:///a/b/Screenshot%20x.png?vmux-raw=1"),
            Some(PathBuf::from("/a/b/Screenshot x.png"))
        );
        assert_eq!(
            raw_media_request("file:///a/b/c.mp4?foo=1&vmux-raw=1"),
            Some(PathBuf::from("/a/b/c.mp4"))
        );
    }

    #[test]
    fn non_raw_returns_none() {
        assert_eq!(raw_media_request("file:///a/b/c.png"), None);
        assert_eq!(raw_media_request("file:///a/b/c.png?other=1"), None);
        assert_eq!(
            raw_media_request("vmux://files/index.html?vmux-raw=1"),
            None
        );
    }

    #[test]
    fn raw_media_request_strips_fragment_before_checking_query_marker() {
        assert_eq!(
            raw_media_request("file:///tmp/doc.pdf?vmux-raw=1#page=2"),
            Some(PathBuf::from("/tmp/doc.pdf"))
        );
        assert_eq!(
            raw_media_request("file:///tmp/my%20file.rs?foo=bar&vmux-raw=1#L3"),
            Some(PathBuf::from("/tmp/my file.rs"))
        );
        assert_eq!(raw_media_request("file:///tmp/doc.pdf#vmux-raw=1"), None);
    }

    #[test]
    fn mime_lookup() {
        assert_eq!(raw_media_mime(Path::new("a.mp4")), "video/mp4");
        assert_eq!(raw_media_mime(Path::new("a.png")), "image/png");
        assert_eq!(
            raw_media_mime(Path::new("a.bin")),
            "application/octet-stream"
        );
    }
}

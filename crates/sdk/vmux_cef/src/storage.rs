use std::fs;
use std::fs::OpenOptions;
use std::path::{Path, PathBuf};

use crate::media_raw::{
    MediaAllowlistPermissions, RawMediaResponse, cors_headers, denied_raw_media_response,
    raw_media_mime,
};

pub fn canonicalize_or_self(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

pub fn build_raw_media_response(
    path: &Path,
    allowlist: &MediaAllowlistPermissions,
) -> RawMediaResponse {
    let canonical = canonicalize_or_self(path);
    let path = canonical.as_path();

    if !allowlist.paths.contains(path) {
        return denied_raw_media_response(404, "text/plain");
    }
    let mime = raw_media_mime(path).to_string();
    let (file, total) = match OpenOptions::new()
        .read(true)
        .open(path)
        .and_then(|file| Ok((file.metadata()?.len() as usize, file)))
    {
        Ok((len, file)) => (file, len),
        Err(_) => return denied_raw_media_response(404, "text/plain"),
    };

    let mut headers = cors_headers();
    headers.push((
        "Content-Security-Policy".to_string(),
        "default-src 'none'; sandbox".to_string(),
    ));
    headers.push(("X-Content-Type-Options".to_string(), "nosniff".to_string()));
    RawMediaResponse {
        status: 200,
        headers,
        mime,
        file: Some(file),
        len: total,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::env;
    use std::io::Read;
    use std::process;

    #[test]
    fn allowlist_gates_raw_media_response() {
        let dir = env::temp_dir().join(format!("vmux_cef_raw_test_{}", process::id()));
        let _ = fs::create_dir_all(&dir);
        let file = dir.join("sample.bin");
        fs::write(&file, b"0123456789").unwrap();

        let allowlist = MediaAllowlistPermissions::default();
        let denied = build_raw_media_response(&file, &allowlist);
        assert_eq!(denied.status, 404);
        assert!(denied.file.is_none());

        let mut set = HashSet::new();
        set.insert(file.clone());
        let allowlist = MediaAllowlistPermissions::from(set);

        let full = build_raw_media_response(&file, &allowlist);
        assert_eq!(full.status, 200);
        assert_eq!(full.len, 10);
        let mut buf = Vec::new();
        full.file.unwrap().read_to_end(&mut buf).unwrap();
        assert_eq!(buf, b"0123456789");

        let _ = MediaAllowlistPermissions::from(HashSet::new());
        let _ = fs::remove_dir_all(&dir);
    }
}

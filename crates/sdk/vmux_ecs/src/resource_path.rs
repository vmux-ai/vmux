use std::fmt;
#[cfg(not(feature = "headless-host"))]
use std::path::Component;
use std::path::{Path, PathBuf};

use bevy_ecs::reflect::ReflectComponent;
use bevy_reflect::std_traits::ReflectDefault;

#[vmux_ecs::component(reflect = "vmux_ecs", default, ord, hash)]
pub struct FilePath(PathBuf);

impl FilePath {
    #[cfg(feature = "headless-host")]
    pub fn resolve(path: impl AsRef<Path>) -> Self {
        let path = path.as_ref();
        if let Ok(canonical) = path.canonicalize() {
            return Self(canonical);
        }
        let lexical = vmux_path::PathIdentity::lexical(path);
        Self(PathBuf::from(vmux_path::PathIdentity::resolve(lexical)))
    }

    #[cfg(not(feature = "headless-host"))]
    pub fn resolve(path: impl AsRef<Path>) -> Self {
        let path = path.as_ref();
        if let Ok(canonical) = path.canonicalize() {
            return Self(canonical);
        }
        let normalized = FilePathOps::normalize_lexical(path);
        if let Ok(canonical) = normalized.canonicalize() {
            return Self(canonical);
        }
        if let (Some(parent), Some(name)) = (normalized.parent(), normalized.file_name())
            && let Ok(canonical_parent) = parent.canonicalize()
        {
            return Self(canonical_parent.join(name));
        }
        Self(normalized)
    }

    #[cfg(feature = "headless-host")]
    pub fn lexical(path: impl AsRef<Path>) -> Self {
        Self(PathBuf::from(vmux_path::PathIdentity::lexical(path)))
    }

    #[cfg(not(feature = "headless-host"))]
    pub fn lexical(path: impl AsRef<Path>) -> Self {
        Self(FilePathOps::normalize_lexical(path.as_ref()))
    }
}

#[derive(Clone, Copy)]
pub struct FilePathOps<'a>(pub &'a FilePath);

impl<'a> FilePathOps<'a> {
    pub fn as_path(self) -> &'a Path {
        &self.0.0
    }

    #[cfg(not(feature = "headless-host"))]
    fn normalize_lexical(path: &Path) -> PathBuf {
        let mut normalized = PathBuf::new();
        for component in path.components() {
            match component {
                Component::CurDir => {}
                Component::ParentDir => match normalized.components().next_back() {
                    Some(Component::Normal(_)) => {
                        normalized.pop();
                    }
                    Some(Component::ParentDir) | None if !path.is_absolute() => {
                        normalized.push("..");
                    }
                    _ => {}
                },
                _ => normalized.push(component.as_os_str()),
            }
        }
        normalized
    }
}

impl AsRef<Path> for FilePath {
    fn as_ref(&self) -> &Path {
        FilePathOps(self).as_path()
    }
}

impl From<&Path> for FilePath {
    fn from(path: &Path) -> Self {
        Self::resolve(path)
    }
}

impl From<PathBuf> for FilePath {
    fn from(path: PathBuf) -> Self {
        Self::resolve(path)
    }
}

impl From<&str> for FilePath {
    fn from(path: &str) -> Self {
        Self::resolve(path)
    }
}

impl From<FilePath> for PathBuf {
    fn from(path: FilePath) -> Self {
        path.0
    }
}

#[vmux_ecs::component(reflect = "vmux_ecs", default, ord, hash)]
pub struct ContentDigest(String);

impl ContentDigest {
    pub fn sha256(bytes: &[u8]) -> Self {
        crate::driver::resource_path::ContentDigestIo::sha256(bytes)
    }

    pub fn from_file(path: impl AsRef<Path>) -> std::io::Result<Self> {
        crate::driver::resource_path::ContentDigestIo::from_file(path)
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        let Some((algorithm, hex)) = trimmed.split_once(':') else {
            return Err("content digest must use <algorithm>:<hex> format".into());
        };
        if algorithm.is_empty()
            || !algorithm
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            return Err("content digest algorithm is invalid".into());
        }
        if hex.is_empty() || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("content digest hex payload is invalid".into());
        }
        Ok(Self(format!(
            "{}:{}",
            algorithm.to_ascii_lowercase(),
            hex.to_ascii_lowercase()
        )))
    }
}

pub struct ContentDigestOps<'a>(pub &'a ContentDigest);

impl<'a> ContentDigestOps<'a> {
    pub fn as_str(&self) -> &'a str {
        &self.0.0
    }

    pub fn algorithm(&self) -> Option<&'a str> {
        self.0.0.split_once(':').map(|(algorithm, _)| algorithm)
    }

    pub fn hex(&self) -> Option<&'a str> {
        self.0.0.split_once(':').map(|(_, hex)| hex)
    }

    pub fn matches_bytes(&self, bytes: &[u8]) -> bool {
        self.algorithm() == Some("sha256") && ContentDigest::sha256(bytes) == *self.0
    }
}

impl fmt::Display for ContentDigest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_path_normalizes_lexical_and_existing_filesystem_paths() {
        assert_eq!(
            FilePathOps(&FilePath::lexical("a/./b/../c")).as_path(),
            Path::new("a/c")
        );
        assert_eq!(
            FilePathOps(&FilePath::lexical("../../a")).as_path(),
            Path::new("../../a")
        );

        let directory = tempfile::tempdir().unwrap();
        let canonical_dir = directory.path().canonicalize().unwrap();
        let existing = directory.path().join("note.md");
        std::fs::write(&existing, b"hello").unwrap();

        assert_eq!(
            FilePathOps(&FilePath::resolve(&existing)).as_path(),
            canonical_dir.join("note.md")
        );
        assert_eq!(
            FilePathOps(&FilePath::resolve(directory.path().join("missing.md"))).as_path(),
            canonical_dir.join("missing.md")
        );
    }

    #[test]
    fn content_digest_matches_standard_sha256_vectors_and_files() {
        assert_eq!(
            ContentDigestOps(&ContentDigest::sha256(b"")).as_str(),
            "sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            ContentDigestOps(&ContentDigest::sha256(b"abc")).as_str(),
            "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            ContentDigestOps(&ContentDigest::sha256(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            ))
            .as_str(),
            "sha256:248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );

        let parsed = ContentDigest::parse("SHA256:BA7816BF").unwrap();
        assert_eq!(ContentDigestOps(&parsed).algorithm(), Some("sha256"));
        assert_eq!(ContentDigestOps(&parsed).hex(), Some("ba7816bf"));
        assert!(ContentDigest::parse("missing-colon").is_err());
        assert!(ContentDigest::parse("sha256:not-hex").is_err());

        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("sample.txt");
        std::fs::write(&file, b"abc").unwrap();
        let digest = ContentDigest::from_file(&file).unwrap();
        assert!(ContentDigestOps(&digest).matches_bytes(b"abc"));
        assert!(!ContentDigestOps(&digest).matches_bytes(b"abd"));
    }
}

use std::error::Error;
use std::fmt::{self, Write as _};
use std::io::{self, Read};
#[cfg(not(feature = "headless-host"))]
use std::path::Component;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use bevy_ecs::reflect::ReflectComponent;
use bevy_reflect::std_traits::ReflectDefault;

use crate::platform::OpenedRegularFile;

#[vmux_ecs::component(reflect = "vmux_ecs", default, ord, hash)]
pub struct FilePath(PathBuf);

impl AsRef<Path> for FilePath {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

#[cfg(feature = "headless-host")]
impl From<&Path> for FilePath {
    fn from(path: &Path) -> Self {
        if let Ok(canonical) = path.canonicalize() {
            return Self(canonical);
        }
        let lexical = PathBuf::from(vmux_path::LexicalPath(path));
        Self(PathBuf::from(vmux_path::PathIdentity::from(lexical)))
    }
}

#[cfg(not(feature = "headless-host"))]
impl From<&Path> for FilePath {
    fn from(path: &Path) -> Self {
        if let Ok(canonical) = path.canonicalize() {
            return Self(canonical);
        }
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
}

impl From<PathBuf> for FilePath {
    fn from(path: PathBuf) -> Self {
        Self::from(path.as_path())
    }
}

impl From<&str> for FilePath {
    fn from(path: &str) -> Self {
        Self::from(Path::new(path))
    }
}

impl From<FilePath> for PathBuf {
    fn from(path: FilePath) -> Self {
        path.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentDigestError {
    MissingDelimiter,
    InvalidAlgorithm,
    InvalidHexPayload,
}

impl fmt::Display for ContentDigestError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingDelimiter => {
                formatter.write_str("content digest must use <algorithm>:<hex> format")
            }
            Self::InvalidAlgorithm => formatter.write_str("content digest algorithm is invalid"),
            Self::InvalidHexPayload => formatter.write_str("content digest hex payload is invalid"),
        }
    }
}

impl Error for ContentDigestError {}

#[vmux_ecs::component(reflect = "vmux_ecs", default, ord, hash)]
pub struct ContentDigest(String);

impl From<&[u8]> for ContentDigest {
    fn from(mut bytes: &[u8]) -> Self {
        Self::try_from(&mut bytes as &mut dyn Read).expect("in-memory sha256 read cannot fail")
    }
}

impl TryFrom<&Path> for ContentDigest {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        let mut file = OpenedRegularFile::try_from(path)?.0;
        Self::try_from(&mut file as &mut dyn Read)
    }
}

impl FromStr for ContentDigest {
    type Err = ContentDigestError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        let trimmed = raw.trim();
        let Some((algorithm, hex)) = trimmed.split_once(':') else {
            return Err(ContentDigestError::MissingDelimiter);
        };
        if algorithm.is_empty()
            || !algorithm
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            return Err(ContentDigestError::InvalidAlgorithm);
        }
        if hex.is_empty() || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(ContentDigestError::InvalidHexPayload);
        }
        Ok(Self(format!(
            "{}:{}",
            algorithm.to_ascii_lowercase(),
            hex.to_ascii_lowercase()
        )))
    }
}

impl AsRef<str> for ContentDigest {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ContentDigest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

const SHA256_INIT: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

impl TryFrom<&mut dyn Read> for ContentDigest {
    type Error = io::Error;

    fn try_from(reader: &mut dyn Read) -> io::Result<Self> {
        let mut state = SHA256_INIT;
        let mut buf = [0u8; 8192];
        let mut tail = [0u8; 128];
        let mut tail_len = 0usize;
        let mut total_bytes = 0u64;
        let mut eof = false;
        while !eof {
            let read = loop {
                match reader.read(&mut buf) {
                    Ok(count) => break count,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) => return Err(error),
                }
            };
            let slice = if read == 0 {
                eof = true;
                let bit_len = total_bytes.wrapping_mul(8);
                buf[..tail_len].copy_from_slice(&tail[..tail_len]);
                buf[tail_len] = 0x80;
                let target_len = if tail_len + 1 > 56 { 128 } else { 64 };
                buf[tail_len + 1..target_len - 8].fill(0);
                buf[target_len - 8..target_len].copy_from_slice(&bit_len.to_be_bytes());
                tail_len = 0;
                &buf[..target_len]
            } else {
                total_bytes = total_bytes.wrapping_add(read as u64);
                &buf[..read]
            };
            let mut offset = 0usize;
            while offset < slice.len() {
                let block: &[u8] = if tail_len > 0 || (slice.len() - offset) < 64 {
                    let take = (64 - tail_len).min(slice.len() - offset);
                    tail[tail_len..tail_len + take].copy_from_slice(&slice[offset..offset + take]);
                    tail_len += take;
                    offset += take;
                    if tail_len < 64 {
                        break;
                    }
                    tail_len = 0;
                    &tail[..64]
                } else {
                    let start = offset;
                    offset += 64;
                    &slice[start..offset]
                };
                let mut words = [0u32; 64];
                for (index, chunk) in block.chunks_exact(4).enumerate() {
                    words[index] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                }
                for i in 16..64 {
                    let s0 = words[i - 15].rotate_right(7)
                        ^ words[i - 15].rotate_right(18)
                        ^ (words[i - 15] >> 3);
                    let s1 = words[i - 2].rotate_right(17)
                        ^ words[i - 2].rotate_right(19)
                        ^ (words[i - 2] >> 10);
                    words[i] = words[i - 16]
                        .wrapping_add(s0)
                        .wrapping_add(words[i - 7])
                        .wrapping_add(s1);
                }
                let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
                for (&word, &constant) in words.iter().zip(&SHA256_K) {
                    let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
                    let ch = (e & f) ^ ((!e) & g);
                    let t1 = h
                        .wrapping_add(s1)
                        .wrapping_add(ch)
                        .wrapping_add(constant)
                        .wrapping_add(word);
                    let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
                    let maj = (a & b) ^ (a & c) ^ (b & c);
                    let t2 = s0.wrapping_add(maj);
                    (h, g, f, e, d, c, b, a) =
                        (g, f, e, d.wrapping_add(t1), c, b, a, t1.wrapping_add(t2));
                }
                for (slot, delta) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
                    *slot = slot.wrapping_add(delta);
                }
            }
        }
        let mut encoded = String::with_capacity(7 + 64);
        encoded.push_str("sha256:");
        for word in state {
            let _ = write!(&mut encoded, "{word:08x}");
        }
        Ok(encoded.parse().expect("formatted sha256 digest is valid"))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn file_path_normalizes_lexical_and_existing_filesystem_paths() {
        assert_eq!(
            FilePath::from("/nonexistent/a/./b/../c").as_ref(),
            Path::new("/nonexistent/a/c")
        );
        assert!(FilePath::from("a/./b/../c").as_ref().ends_with("a/c"));

        let directory = tempfile::tempdir().unwrap();
        let canonical_dir = directory.path().canonicalize().unwrap();
        let existing = directory.path().join("note.md");
        fs::write(&existing, b"hello").unwrap();

        assert_eq!(
            FilePath::from(existing.as_path()).as_ref(),
            canonical_dir.join("note.md")
        );
        assert_eq!(
            FilePath::from(directory.path().join("missing.md")).as_ref(),
            canonical_dir.join("missing.md")
        );
    }

    #[test]
    fn content_digest_matches_standard_sha256_vectors_and_files() {
        assert_eq!(
            ContentDigest::from(b"".as_slice()).as_ref(),
            "sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            ContentDigest::from(b"abc".as_slice()).as_ref(),
            "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            ContentDigest::from(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq".as_slice()
            )
            .as_ref(),
            "sha256:248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );

        let parsed = "SHA256:BA7816BF".parse::<ContentDigest>().unwrap();
        assert_eq!(
            parsed.as_ref().split_once(':'),
            Some(("sha256", "ba7816bf"))
        );
        assert!("missing-colon".parse::<ContentDigest>().is_err());
        assert!("sha256:not-hex".parse::<ContentDigest>().is_err());

        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("sample.txt");
        fs::write(&file, b"abc").unwrap();
        let digest = ContentDigest::try_from(file.as_path()).unwrap();
        assert_eq!(digest, ContentDigest::from(b"abc".as_slice()));
        assert_ne!(digest, ContentDigest::from(b"abd".as_slice()));

        let chunked = directory.path().join("chunked.bin");
        let payload = vec![b'z'; 20_000];
        fs::write(&chunked, &payload).unwrap();
        assert_eq!(
            ContentDigest::try_from(chunked.as_path()).unwrap(),
            ContentDigest::from(payload.as_slice())
        );
    }
}

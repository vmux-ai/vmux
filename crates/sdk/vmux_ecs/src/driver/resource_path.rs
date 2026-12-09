use std::fmt::Write;
use std::fs::OpenOptions;
use std::io::{self, Read};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use crate::resource_path::ContentDigest;

pub(crate) struct ContentDigestIo;

impl ContentDigestIo {
    const SHA256_INIT: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    const SHA256_K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    pub(crate) fn from_file(path: impl AsRef<Path>) -> io::Result<ContentDigest> {
        let path = path.as_ref();
        let meta = std::fs::metadata(path)?;
        if !meta.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "content digest requires a regular file",
            ));
        }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NONBLOCK);
        let file = options.open(path)?;
        if !file.metadata()?.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "content digest requires a regular file",
            ));
        }
        Self::hash_reader(file)
    }

    pub(crate) fn sha256(bytes: &[u8]) -> ContentDigest {
        Self::hash_reader(bytes).expect("in-memory sha256 read cannot fail")
    }

    fn hash_reader(mut reader: impl Read) -> io::Result<ContentDigest> {
        let mut state = Self::SHA256_INIT;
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
                let mut padded_len = tail_len + 1;
                let target_len = if padded_len > 56 { 128 } else { 64 };
                buf[padded_len..target_len - 8].fill(0);
                buf[target_len - 8..target_len].copy_from_slice(&bit_len.to_be_bytes());
                padded_len = target_len;
                tail_len = 0;
                &buf[..padded_len]
            } else {
                total_bytes = total_bytes.wrapping_add(read as u64);
                &buf[..read]
            };
            let mut offset = 0usize;
            while offset < slice.len() {
                let block_slice: &[u8] = if tail_len > 0 || (slice.len() - offset) < 64 {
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
                for (index, chunk) in block_slice.chunks_exact(4).enumerate() {
                    words[index] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                }
                for index in 16..64 {
                    let s0 = words[index - 15].rotate_right(7)
                        ^ words[index - 15].rotate_right(18)
                        ^ (words[index - 15] >> 3);
                    let s1 = words[index - 2].rotate_right(17)
                        ^ words[index - 2].rotate_right(19)
                        ^ (words[index - 2] >> 10);
                    words[index] = words[index - 16]
                        .wrapping_add(s0)
                        .wrapping_add(words[index - 7])
                        .wrapping_add(s1);
                }
                let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
                for (&word, &constant) in words.iter().zip(&Self::SHA256_K) {
                    let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
                    let choice = (e & f) ^ ((!e) & g);
                    let temp1 = h
                        .wrapping_add(s1)
                        .wrapping_add(choice)
                        .wrapping_add(constant)
                        .wrapping_add(word);
                    let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
                    let majority = (a & b) ^ (a & c) ^ (b & c);
                    let temp2 = s0.wrapping_add(majority);
                    h = g;
                    g = f;
                    f = e;
                    e = d.wrapping_add(temp1);
                    d = c;
                    c = b;
                    b = a;
                    a = temp1.wrapping_add(temp2);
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
        Ok(ContentDigest::parse(&encoded).expect("formatted sha256 digest is valid"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_vectors_across_block_boundaries() {
        assert_eq!(
            crate::ContentDigestOps(&ContentDigestIo::sha256(b"")).as_str(),
            "sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            crate::ContentDigestOps(&ContentDigestIo::sha256(b"abc")).as_str(),
            "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("chunked.bin");
        let payload = vec![b'z'; 20_000];
        std::fs::write(&file, &payload).unwrap();
        assert_eq!(
            ContentDigestIo::from_file(&file).unwrap(),
            ContentDigestIo::sha256(&payload)
        );
    }
}

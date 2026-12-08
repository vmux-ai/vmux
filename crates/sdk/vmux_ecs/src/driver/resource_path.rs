use std::fmt::Write;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use crate::resource_path::ContentDigest;

pub(crate) struct ContentDigestIo;

impl ContentDigestIo {
    pub(crate) fn from_file(path: impl AsRef<Path>) -> io::Result<ContentDigest> {
        let path = path.as_ref();
        let meta = std::fs::metadata(path)?;
        if !meta.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "content digest requires a regular file",
            ));
        }
        let file = File::open(path)?;
        if !file.metadata()?.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "content digest requires a regular file",
            ));
        }
        Sha256Stream::new().hash_reader(file)
    }

    pub(crate) fn sha256(bytes: &[u8]) -> ContentDigest {
        Sha256Stream::new()
            .hash_reader(bytes)
            .expect("in-memory sha256 read cannot fail")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_vectors_across_block_boundaries() {
        assert_eq!(
            ContentDigestIo::sha256(b"").as_str(),
            "sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            ContentDigestIo::sha256(b"abc").as_str(),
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

struct Sha256Stream {
    state: [u32; 8],
    tail: [u8; 64],
    tail_len: usize,
    total_bytes: u64,
}

impl Sha256Stream {
    const INIT: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    const K: [u32; 64] = [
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

    fn new() -> Self {
        Self {
            state: Self::INIT,
            tail: [0u8; 64],
            tail_len: 0,
            total_bytes: 0,
        }
    }

    fn hash_reader(mut self, mut reader: impl Read) -> io::Result<ContentDigest> {
        let mut buf = [0u8; 8192];
        loop {
            let read = reader.read(&mut buf)?;
            if read == 0 {
                break;
            }
            self.update(&buf[..read]);
        }
        Ok(self.finish())
    }

    fn update(&mut self, bytes: &[u8]) {
        self.total_bytes = self.total_bytes.wrapping_add(bytes.len() as u64);
        let mut offset = 0usize;
        if self.tail_len > 0 {
            let take = (64 - self.tail_len).min(bytes.len());
            self.tail[self.tail_len..self.tail_len + take].copy_from_slice(&bytes[..take]);
            self.tail_len += take;
            offset = take;
            if self.tail_len == 64 {
                let block = self.tail;
                self.compress(&block);
                self.tail_len = 0;
            }
        }
        while offset + 64 <= bytes.len() {
            let block: &[u8; 64] = bytes[offset..offset + 64].try_into().unwrap();
            self.compress(block);
            offset += 64;
        }
        if offset < bytes.len() {
            let rem = bytes.len() - offset;
            self.tail[..rem].copy_from_slice(&bytes[offset..]);
            self.tail_len = rem;
        }
    }

    fn finish(mut self) -> ContentDigest {
        let bit_len = self.total_bytes.wrapping_mul(8);
        self.tail[self.tail_len] = 0x80;
        self.tail_len += 1;
        if self.tail_len > 56 {
            self.tail[self.tail_len..64].fill(0);
            let block = self.tail;
            self.compress(&block);
            self.tail.fill(0);
        } else {
            self.tail[self.tail_len..56].fill(0);
        }
        self.tail[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.tail;
        self.compress(&block);
        let mut encoded = String::with_capacity(7 + 64);
        encoded.push_str("sha256:");
        for word in self.state {
            let _ = write!(&mut encoded, "{word:08x}");
        }
        ContentDigest::parse(&encoded).expect("formatted sha256 digest is valid")
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut words = [0u32; 64];
        for (index, chunk) in block.chunks_exact(4).enumerate() {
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
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for (&word, &constant) in words.iter().zip(&Self::K) {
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
        for (slot, delta) in self.state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *slot = slot.wrapping_add(delta);
        }
    }
}

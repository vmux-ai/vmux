use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ring::signature::{ED25519, UnparsedPublicKey};

const BLAKE2B_IV: [u64; 8] = [
    0x6a09_e667_f3bc_c908,
    0xbb67_ae85_84ca_a73b,
    0x3c6e_f372_fe94_f82b,
    0xa54f_f53a_5f1d_36f1,
    0x510e_527f_ade6_82d1,
    0x9b05_688c_2b3e_6c1f,
    0x1f83_d9ab_fb41_bd6b,
    0x5be0_cd19_137e_2179,
];

const BLAKE2B_SIGMA: [[usize; 16]; 10] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
    [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
    [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
    [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
    [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
    [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
    [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
    [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
    [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
];

struct Blake2b512Digest([u8; 64]);

impl From<&[u8]> for Blake2b512Digest {
    fn from(input: &[u8]) -> Self {
        let mut h = BLAKE2B_IV;
        h[0] ^= 0x0101_0000 ^ 64;
        let compress = |h: &mut [u64; 8], block: &[u8; 128], total_len: u128, last: bool| {
            let mut m = [0u64; 16];
            for (index, chunk) in block.chunks_exact(8).enumerate() {
                m[index] = u64::from_le_bytes([
                    chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7],
                ]);
            }
            let mut v = [0u64; 16];
            v[..8].copy_from_slice(h);
            v[8..].copy_from_slice(&BLAKE2B_IV);
            v[12] ^= total_len as u64;
            v[13] ^= (total_len >> 64) as u64;
            if last {
                v[14] = !v[14];
            }
            let mix =
                |v: &mut [u64; 16], a: usize, b: usize, c: usize, d: usize, x: u64, y: u64| {
                    v[a] = v[a].wrapping_add(v[b]).wrapping_add(x);
                    v[d] = (v[d] ^ v[a]).rotate_right(32);
                    v[c] = v[c].wrapping_add(v[d]);
                    v[b] = (v[b] ^ v[c]).rotate_right(24);
                    v[a] = v[a].wrapping_add(v[b]).wrapping_add(y);
                    v[d] = (v[d] ^ v[a]).rotate_right(16);
                    v[c] = v[c].wrapping_add(v[d]);
                    v[b] = (v[b] ^ v[c]).rotate_right(63);
                };
            for round in 0..12 {
                let s = BLAKE2B_SIGMA[round % 10];
                mix(&mut v, 0, 4, 8, 12, m[s[0]], m[s[1]]);
                mix(&mut v, 1, 5, 9, 13, m[s[2]], m[s[3]]);
                mix(&mut v, 2, 6, 10, 14, m[s[4]], m[s[5]]);
                mix(&mut v, 3, 7, 11, 15, m[s[6]], m[s[7]]);
                mix(&mut v, 0, 5, 10, 15, m[s[8]], m[s[9]]);
                mix(&mut v, 1, 6, 11, 12, m[s[10]], m[s[11]]);
                mix(&mut v, 2, 7, 8, 13, m[s[12]], m[s[13]]);
                mix(&mut v, 3, 4, 9, 14, m[s[14]], m[s[15]]);
            }
            for i in 0..8 {
                h[i] ^= v[i] ^ v[i + 8];
            }
        };
        let mut offset = 0usize;
        let mut total = 0u128;
        while input.len().saturating_sub(offset) > 128 {
            let mut block = [0u8; 128];
            block.copy_from_slice(&input[offset..offset + 128]);
            offset += 128;
            total += 128;
            compress(&mut h, &block, total, false);
        }
        let mut final_block = [0u8; 128];
        let remaining = &input[offset..];
        final_block[..remaining.len()].copy_from_slice(remaining);
        total += remaining.len() as u128;
        compress(&mut h, &final_block, total, true);
        let mut out = [0u8; 64];
        for (index, word) in h.iter().enumerate() {
            out[index * 8..(index + 1) * 8].copy_from_slice(&word.to_le_bytes());
        }
        Self(out)
    }
}

pub(super) struct VerifiedSignature;

impl TryFrom<(&[u8], &str, &str)> for VerifiedSignature {
    type Error = String;

    fn try_from((archive, signature_b64, pubkey_b64): (&[u8], &str, &str)) -> Result<Self, String> {
        let sig_bytes = STANDARD
            .decode(signature_b64.trim())
            .map_err(|error| format!("bad update signature base64: {error}"))?;
        let sig_text = String::from_utf8(sig_bytes)
            .map_err(|error| format!("bad update signature utf8: {error}"))?;
        let mut sig_lines = sig_text.trim().lines();
        let untrusted = sig_lines
            .next()
            .ok_or_else(|| "bad update signature: missing comment".to_string())?
            .trim();
        if !untrusted.starts_with("untrusted comment:") {
            return Err("bad update signature: missing untrusted comment".to_string());
        }
        let sig_raw = STANDARD
            .decode(
                sig_lines
                    .next()
                    .ok_or_else(|| "bad update signature: missing payload".to_string())?
                    .trim(),
            )
            .map_err(|error| format!("bad update signature: {error}"))?;
        let trusted_comment = sig_lines
            .next()
            .ok_or_else(|| "bad update signature: missing trusted comment".to_string())?
            .trim_end_matches('\r')
            .strip_prefix("trusted comment: ")
            .ok_or_else(|| "bad update signature: invalid trusted comment".to_string())?;
        let global_raw = STANDARD
            .decode(
                sig_lines
                    .next()
                    .ok_or_else(|| "bad update signature: missing global signature".to_string())?
                    .trim(),
            )
            .map_err(|error| format!("bad update signature: {error}"))?;
        if sig_lines.any(|line| !line.trim().is_empty())
            || sig_raw.len() != 74
            || &sig_raw[0..2] != b"ED"
            || global_raw.len() != 64
        {
            return Err("bad update signature: invalid prehashed minisign structure".to_string());
        }
        let key_bytes = STANDARD
            .decode(pubkey_b64.trim())
            .map_err(|error| format!("bad update pubkey base64: {error}"))?;
        let key_text = String::from_utf8(key_bytes)
            .map_err(|error| format!("bad update pubkey utf8: {error}"))?;
        let key_encoded = if key_text.trim().contains('\n') {
            key_text
                .trim()
                .lines()
                .nth(1)
                .ok_or_else(|| "bad update pubkey: missing key line".to_string())?
                .trim()
        } else {
            key_text.trim()
        };
        let key_raw = STANDARD
            .decode(key_encoded)
            .map_err(|error| format!("bad update pubkey: {error}"))?;
        if key_raw.len() != 42 || &key_raw[0..2] != b"Ed" {
            return Err("bad update pubkey: invalid minisign public key".to_string());
        }
        if key_raw[2..10] != sig_raw[2..10] {
            return Err("update signature verification failed: key id mismatch".to_string());
        }
        let verifier = UnparsedPublicKey::new(&ED25519, &key_raw[10..42]);
        let digest = Blake2b512Digest::from(archive).0;
        verifier
            .verify(&digest, &sig_raw[10..74])
            .map_err(|_| "update signature verification failed".to_string())?;
        let mut global_msg = Vec::with_capacity(64 + trusted_comment.len());
        global_msg.extend_from_slice(&sig_raw[10..74]);
        global_msg.extend_from_slice(trusted_comment.as_bytes());
        verifier
            .verify(&global_msg, &global_raw)
            .map_err(|_| "update signature verification failed".to_string())?;
        Ok(Self)
    }
}

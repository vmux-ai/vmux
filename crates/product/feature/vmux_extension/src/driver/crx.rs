use std::io::Read;
use std::path::Path;

use crate::crx::{ChromeExtensionId, CrxHeader, SpkiKey};

pub(crate) struct CrxArchive(Vec<u8>);

impl CrxArchive {
    const MAX_ENTRIES: usize = 4_096;
    const MAX_FILE_BYTES: u64 = 50 * 1024 * 1024;
    const MAX_TOTAL_BYTES: u64 = 200 * 1024 * 1024;

    pub(crate) fn new(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    pub(crate) fn unpack(&self, destination: &Path) -> Result<(), String> {
        let offset = CrxHeader::zip_offset(&self.0)?;
        let cursor = std::io::Cursor::new(&self.0[offset..]);
        let mut archive = zip::ZipArchive::new(cursor).map_err(|error| error.to_string())?;
        if archive.len() > Self::MAX_ENTRIES {
            return Err("crx archive exceeds maximum entry count".to_string());
        }
        let mut total_bytes: u64 = 0;
        for index in 0..archive.len() {
            let file = archive.by_index(index).map_err(|error| error.to_string())?;
            if file.is_symlink() {
                continue;
            }
            let Some(name) = file.enclosed_name() else {
                continue;
            };
            let output = destination.join(name);
            if file.is_dir() {
                crate::driver::fs::ExtensionFsIo::create_dir_all(&output)
                    .map_err(|error| error.to_string())?;
                continue;
            }
            if let Some(parent) = output.parent() {
                crate::driver::fs::ExtensionFsIo::create_dir_all(parent)
                    .map_err(|error| error.to_string())?;
            }
            let mut bytes = Vec::new();
            let mut limited = file.take(Self::MAX_FILE_BYTES + 1);
            limited
                .read_to_end(&mut bytes)
                .map_err(|error| error.to_string())?;
            if (bytes.len() as u64) > Self::MAX_FILE_BYTES {
                return Err("crx entry exceeds maximum uncompressed file size".to_string());
            }
            total_bytes = total_bytes.saturating_add(bytes.len() as u64);
            if total_bytes > Self::MAX_TOTAL_BYTES {
                return Err("crx archive exceeds maximum uncompressed size".to_string());
            }
            crate::driver::fs::ExtensionFsIo::write(&output, bytes)
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    pub(crate) fn verify_for(&self, expected_id: &str) -> Result<Vec<u8>, String> {
        let Some(expected_raw_id) = ChromeExtensionId::decode_raw_id(expected_id) else {
            return Err(format!("invalid extension id {expected_id}"));
        };
        let (header, zip_bytes) = CrxHeader::split_v3(&self.0)?;
        let (proofs, signed_header_data) = header.parse()?;
        let Some(signed_header_data) = signed_header_data else {
            return Err("crx3 header missing signed_header_data".to_string());
        };
        let header_crx_id = CrxHeader(signed_header_data)
            .signed_crx_id()
            .ok_or_else(|| "crx3 signed_header_data missing crx_id".to_string())?;
        if header_crx_id != expected_raw_id {
            return Err(format!(
                "crx3 signed crx_id does not match extension {expected_id}"
            ));
        }
        let signed_len = u32::try_from(signed_header_data.len())
            .map_err(|_| "crx3 signed_header_data too large".to_string())?;
        let mut payload = Vec::with_capacity(16 + 4 + signed_header_data.len() + zip_bytes.len());
        payload.extend_from_slice(b"CRX3 SignedData\x00");
        payload.extend_from_slice(&signed_len.to_le_bytes());
        payload.extend_from_slice(signed_header_data);
        payload.extend_from_slice(zip_bytes);

        for (is_rsa, public_key, signature_bytes) in proofs {
            if ChromeExtensionId::from_public_key(public_key).as_str() != expected_id {
                continue;
            }
            if self.verify_signature(is_rsa, public_key, &payload, signature_bytes) {
                return Ok(public_key.to_vec());
            }
        }
        Err(format!(
            "CRX signature verification failed for extension {expected_id}"
        ))
    }

    fn verify_signature(&self, is_rsa: bool, spki: &[u8], payload: &[u8], sig: &[u8]) -> bool {
        let Some(key_bytes) = SpkiKey(spki).bit_string() else {
            return false;
        };
        if is_rsa {
            let verifier = ring::signature::UnparsedPublicKey::new(
                &ring::signature::RSA_PKCS1_2048_8192_SHA256,
                key_bytes,
            );
            verifier.verify(payload, sig).is_ok()
        } else {
            let verifier = ring::signature::UnparsedPublicKey::new(
                &ring::signature::ECDSA_P256_SHA256_ASN1,
                key_bytes,
            );
            verifier.verify(payload, sig).is_ok()
        }
    }
}

use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;

pub struct CrxArchive(Vec<u8>);

impl CrxArchive {
    pub fn new(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    pub fn zip_offset(&self) -> Result<usize, String> {
        if self.0.len() < 16 || &self.0[0..4] != b"Cr24" {
            return Err("not a crx (bad magic)".into());
        }
        let version = u32::from_le_bytes(self.0[4..8].try_into().unwrap());
        match version {
            3 => {
                let header_len = u32::from_le_bytes(self.0[8..12].try_into().unwrap()) as usize;
                12usize
                    .checked_add(header_len)
                    .filter(|offset| *offset <= self.0.len())
                    .ok_or_else(|| "crx3 header length out of range".to_string())
            }
            2 => {
                let public_key_len = u32::from_le_bytes(self.0[8..12].try_into().unwrap()) as usize;
                let signature_len = u32::from_le_bytes(self.0[12..16].try_into().unwrap()) as usize;
                16usize
                    .checked_add(public_key_len)
                    .and_then(|offset| offset.checked_add(signature_len))
                    .filter(|offset| *offset <= self.0.len())
                    .ok_or_else(|| "crx2 header length out of range".to_string())
            }
            version => Err(format!("unsupported crx version {version}")),
        }
    }

    const MAX_ENTRIES: usize = 4_096;
    const MAX_FILE_BYTES: u64 = 50 * 1024 * 1024;
    const MAX_TOTAL_BYTES: u64 = 200 * 1024 * 1024;

    pub fn unpack(&self, destination: &Path) -> Result<(), String> {
        let offset = self.zip_offset()?;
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

    pub fn verify_for(&self, expected_id: &str) -> Result<Vec<u8>, String> {
        let Some(expected_raw_id) = ChromeExtensionId::decode_raw_id(expected_id) else {
            return Err(format!("invalid extension id {expected_id}"));
        };
        if self.0.len() < 12 || &self.0[0..4] != b"Cr24" {
            return Err("not a crx (bad magic)".into());
        }
        let version = u32::from_le_bytes(self.0[4..8].try_into().unwrap());
        if version != 3 {
            return Err(format!(
                "crx version {version} is not supported for verified install"
            ));
        }
        let header_len = u32::from_le_bytes(self.0[8..12].try_into().unwrap()) as usize;
        let header_end = 12usize
            .checked_add(header_len)
            .filter(|end| *end <= self.0.len())
            .ok_or_else(|| "crx3 header length out of range".to_string())?;
        let header = &self.0[12..header_end];
        let zip_bytes = &self.0[header_end..];
        let (proofs, signed_header_data) = Self::parse_crx3_header(header)?;
        let Some(signed_header_data) = signed_header_data else {
            return Err("crx3 header missing signed_header_data".to_string());
        };
        let header_crx_id = Self::signed_data_crx_id(signed_header_data)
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
            if Self::verify_spki_signature(is_rsa, public_key, &payload, signature_bytes) {
                return Ok(public_key.to_vec());
            }
        }
        Err(format!(
            "CRX signature verification failed for extension {expected_id}"
        ))
    }

    fn parse_crx3_header(
        header: &[u8],
    ) -> Result<(Vec<(bool, &[u8], &[u8])>, Option<&[u8]>), String> {
        let mut proofs = Vec::new();
        let mut signed_header_data = None;
        let mut index = 0;
        while index < header.len() {
            let (tag, advanced) = Self::read_varint(header, index)
                .ok_or_else(|| "malformed crx3 header".to_string())?;
            index += advanced;
            match tag & 7 {
                0 => {
                    let (_, adv) = Self::read_varint(header, index)
                        .ok_or_else(|| "malformed crx3 varint".to_string())?;
                    index += adv;
                }
                1 => {
                    index = index
                        .checked_add(8)
                        .filter(|i| *i <= header.len())
                        .ok_or_else(|| "truncated crx3 header".to_string())?
                }
                5 => {
                    index = index
                        .checked_add(4)
                        .filter(|i| *i <= header.len())
                        .ok_or_else(|| "truncated crx3 header".to_string())?
                }
                2 => {
                    let (length, adv) = Self::read_varint(header, index)
                        .ok_or_else(|| "malformed crx3 length".to_string())?;
                    index += adv;
                    let stop = index
                        .checked_add(length as usize)
                        .filter(|s| *s <= header.len())
                        .ok_or_else(|| "truncated crx3 field".to_string())?;
                    let field = &header[index..stop];
                    match tag >> 3 {
                        2 => {
                            if let Some((pk, sig)) = Self::proof_parts(field) {
                                proofs.push((true, pk, sig));
                            }
                        }
                        3 => {
                            if let Some((pk, sig)) = Self::proof_parts(field) {
                                proofs.push((false, pk, sig));
                            }
                        }
                        10000 => signed_header_data = Some(field),
                        _ => {}
                    }
                    index = stop;
                }
                _ => return Err("unsupported protobuf wire type in crx3 header".to_string()),
            }
        }
        Ok((proofs, signed_header_data))
    }

    fn proof_parts(message: &[u8]) -> Option<(&[u8], &[u8])> {
        let mut public_key = None;
        let mut signature_bytes = None;
        let mut index = 0;
        while index < message.len() {
            let (tag, advanced) = Self::read_varint(message, index)?;
            index += advanced;
            match tag & 7 {
                0 => index += Self::read_varint(message, index)?.1,
                1 => index = index.checked_add(8)?,
                5 => index = index.checked_add(4)?,
                2 => {
                    let (length, adv) = Self::read_varint(message, index)?;
                    index += adv;
                    let stop = index.checked_add(length as usize)?;
                    if stop > message.len() {
                        return None;
                    }
                    match tag >> 3 {
                        1 => public_key = Some(&message[index..stop]),
                        2 => signature_bytes = Some(&message[index..stop]),
                        _ => {}
                    }
                    index = stop;
                }
                _ => return None,
            }
        }
        Some((public_key?, signature_bytes?))
    }

    fn signed_data_crx_id(message: &[u8]) -> Option<&[u8]> {
        let mut index = 0;
        while index < message.len() {
            let (tag, advanced) = Self::read_varint(message, index)?;
            index += advanced;
            match tag & 7 {
                0 => index += Self::read_varint(message, index)?.1,
                1 => index = index.checked_add(8)?,
                5 => index = index.checked_add(4)?,
                2 => {
                    let (length, adv) = Self::read_varint(message, index)?;
                    index += adv;
                    let stop = index.checked_add(length as usize)?;
                    if stop > message.len() {
                        return None;
                    }
                    if tag >> 3 == 1 {
                        return Some(&message[index..stop]);
                    }
                    index = stop;
                }
                _ => return None,
            }
        }
        None
    }

    fn verify_spki_signature(is_rsa: bool, spki: &[u8], payload: &[u8], sig: &[u8]) -> bool {
        let Some(key_bytes) = Self::extract_spki_bit_string(spki) else {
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

    fn extract_spki_bit_string(spki: &[u8]) -> Option<&[u8]> {
        let (outer_body, outer_rest) = Self::read_der_tlv(spki, 0x30)?;
        if !outer_rest.is_empty() {
            return None;
        }
        let (_, after_alg) = Self::read_der_tlv(outer_body, 0x30)?;
        let (bit_string, tail) = Self::read_der_tlv(after_alg, 0x03)?;
        if !tail.is_empty() || bit_string.is_empty() || bit_string[0] != 0 {
            return None;
        }
        Some(&bit_string[1..])
    }

    fn read_der_tlv(input: &[u8], expected_tag: u8) -> Option<(&[u8], &[u8])> {
        if *input.first()? != expected_tag {
            return None;
        }
        let first_len = *input.get(1)?;
        let (len, header_len) = if first_len & 0x80 == 0 {
            (first_len as usize, 2usize)
        } else {
            let count = (first_len & 0x7f) as usize;
            if count == 0 || count > 4 || input.len() < 2 + count {
                return None;
            }
            let mut len = 0usize;
            for &byte in &input[2..2 + count] {
                len = (len << 8) | (byte as usize);
            }
            (len, 2 + count)
        };
        let end = header_len.checked_add(len)?;
        if end > input.len() {
            return None;
        }
        Some((&input[header_len..end], &input[end..]))
    }

    pub fn public_key_for(&self, expected_id: &str) -> Option<Vec<u8>> {
        self.public_keys().into_iter().find(|public_key| {
            ChromeExtensionId::from_public_key(public_key).as_str() == expected_id
        })
    }

    pub fn public_keys(&self) -> Vec<Vec<u8>> {
        if self.0.len() < 12 || &self.0[0..4] != b"Cr24" {
            return Vec::new();
        }
        if u32::from_le_bytes(self.0[4..8].try_into().unwrap_or_default()) != 3 {
            return Vec::new();
        }
        let header_len = u32::from_le_bytes(self.0[8..12].try_into().unwrap_or_default()) as usize;
        let Some(end) = 12usize.checked_add(header_len) else {
            return Vec::new();
        };
        if end > self.0.len() {
            return Vec::new();
        }
        Self::header_public_keys(&self.0[12..end])
    }

    fn header_public_keys(header: &[u8]) -> Vec<Vec<u8>> {
        let mut keys = Vec::new();
        let mut index = 0;
        while index < header.len() {
            let Some((tag, advanced)) = Self::read_varint(header, index) else {
                break;
            };
            index += advanced;
            match tag & 7 {
                0 => {
                    let Some((_, advanced)) = Self::read_varint(header, index) else {
                        break;
                    };
                    index += advanced;
                }
                1 => index += 8,
                5 => index += 4,
                2 => {
                    let Some((length, advanced)) = Self::read_varint(header, index) else {
                        break;
                    };
                    index += advanced;
                    let Some(stop) = index.checked_add(length as usize) else {
                        break;
                    };
                    if stop > header.len() {
                        break;
                    }
                    if tag >> 3 == 2
                        && let Some(public_key) = Self::proof_public_key(&header[index..stop])
                    {
                        keys.push(public_key);
                    }
                    index = stop;
                }
                _ => break,
            }
        }
        keys
    }

    fn proof_public_key(message: &[u8]) -> Option<Vec<u8>> {
        let mut index = 0;
        while index < message.len() {
            let (tag, advanced) = Self::read_varint(message, index)?;
            index += advanced;
            match tag & 7 {
                0 => index += Self::read_varint(message, index)?.1,
                1 => index += 8,
                5 => index += 4,
                2 => {
                    let (length, advanced) = Self::read_varint(message, index)?;
                    index += advanced;
                    let stop = index.checked_add(length as usize)?;
                    if stop > message.len() {
                        return None;
                    }
                    if tag >> 3 == 1 {
                        return Some(message[index..stop].to_vec());
                    }
                    index = stop;
                }
                _ => return None,
            }
        }
        None
    }

    fn read_varint(bytes: &[u8], start: usize) -> Option<(u64, usize)> {
        let mut value = 0u64;
        let mut shift = 0u32;
        let mut index = start;
        loop {
            let byte = *bytes.get(index)?;
            index += 1;
            value |= ((byte & 0x7f) as u64) << shift;
            if byte & 0x80 == 0 {
                return Some((value, index - start));
            }
            shift += 7;
            if shift >= 64 {
                return None;
            }
        }
    }
}

pub struct ChromeExtensionId(String);

impl ChromeExtensionId {
    pub fn from_public_key(public_key: &[u8]) -> Self {
        let digest = Sha256::digest(public_key);
        let mut id = String::with_capacity(32);
        for byte in &digest[..16] {
            id.push((b'a' + (byte >> 4)) as char);
            id.push((b'a' + (byte & 0x0f)) as char);
        }
        Self(id)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_string(self) -> String {
        self.0
    }

    pub fn decode_raw_id(id: &str) -> Option<[u8; 16]> {
        let bytes = id.as_bytes();
        if bytes.len() != 32 {
            return None;
        }
        let mut out = [0u8; 16];
        for i in 0..16 {
            let hi = bytes[i * 2];
            let lo = bytes[i * 2 + 1];
            if !(b'a'..=b'p').contains(&hi) || !(b'a'..=b'p').contains(&lo) {
                return None;
            }
            out[i] = ((hi - b'a') << 4) | (lo - b'a');
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    impl CrxArchive {
        fn make_zip() -> Vec<u8> {
            let mut buf = Vec::new();
            {
                let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
                zip.start_file("manifest.json", zip::write::SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(br#"{"name":"x","version":"1.0"}"#).unwrap();
                zip.start_file("sub/popup.html", zip::write::SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(b"<html></html>").unwrap();
                zip.finish().unwrap();
            }
            buf
        }

        fn make_crx3(zip: &[u8]) -> Vec<u8> {
            let header = b"fakeheaderbytes";
            let mut out = Vec::new();
            out.extend_from_slice(b"Cr24");
            out.extend_from_slice(&3u32.to_le_bytes());
            out.extend_from_slice(&(header.len() as u32).to_le_bytes());
            out.extend_from_slice(header);
            out.extend_from_slice(zip);
            out
        }
    }

    #[test]
    fn unpacks_crx3_to_dir() {
        let dir = tempfile::tempdir().unwrap();
        let crx = CrxArchive::make_crx3(&CrxArchive::make_zip());
        CrxArchive::new(crx).unpack(dir.path()).unwrap();
        let manifest = std::fs::read_to_string(dir.path().join("manifest.json")).unwrap();
        assert!(manifest.contains("\"version\":\"1.0\""));
        assert!(dir.path().join("sub/popup.html").exists());
    }

    #[test]
    fn rejects_bad_magic() {
        let dir = tempfile::tempdir().unwrap();
        assert!(
            CrxArchive::new(b"NOPExxxxxxxxxxxx".to_vec())
                .unpack(dir.path())
                .is_err()
        );
    }

    #[test]
    fn computes_crx3_offset() {
        let crx = CrxArchive::make_crx3(&CrxArchive::make_zip());
        assert_eq!(
            CrxArchive::new(crx).zip_offset().unwrap(),
            12 + "fakeheaderbytes".len()
        );
    }

    #[test]
    fn extracts_public_keys_and_matches_id() {
        let header = [0x12u8, 0x08, 0x0a, 0x06, b'P', b'U', b'B', b'K', b'E', b'Y'];
        let mut crx = Vec::new();
        crx.extend_from_slice(b"Cr24");
        crx.extend_from_slice(&3u32.to_le_bytes());
        crx.extend_from_slice(&(header.len() as u32).to_le_bytes());
        crx.extend_from_slice(&header);
        let archive = CrxArchive::new(crx);
        assert_eq!(archive.public_keys(), vec![b"PUBKEY".to_vec()]);
        let id = ChromeExtensionId::from_public_key(b"PUBKEY");
        let id = id.as_str();
        assert_eq!(id.len(), 32);
        assert!(id.bytes().all(|b| (b'a'..=b'p').contains(&b)));
        assert_eq!(archive.public_key_for(id).unwrap(), b"PUBKEY");
        assert!(
            archive
                .public_key_for("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
                .is_none()
        );
    }
}

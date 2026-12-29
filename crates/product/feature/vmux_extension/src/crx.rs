use std::io::{Cursor, Read};
use std::path::Path;

use ring::signature::{ECDSA_P256_SHA256_ASN1, RSA_PKCS1_2048_8192_SHA256, UnparsedPublicKey};
use sha2::{Digest, Sha256};
use vmux_path::{AtomicFile, DirectoryTreeCreated};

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
        let cursor = Cursor::new(&self.0[offset..]);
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
                DirectoryTreeCreated::try_from(output.as_path())
                    .map_err(|error| error.to_string())?;
                continue;
            }
            if let Some(parent) = output.parent() {
                DirectoryTreeCreated::try_from(parent).map_err(|error| error.to_string())?;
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
            AtomicFile::write(&output, &bytes).map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    pub(crate) fn verify_for(&self, expected_id: &str) -> Result<Vec<u8>, String> {
        let expected_extension_id = ChromeExtensionId::try_from(expected_id)?;
        let expected_raw_id = <[u8; 16]>::from(&expected_extension_id);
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
            if SpkiKey(public_key).verify_signature(is_rsa, &payload, signature_bytes) {
                return Ok(public_key.to_vec());
            }
        }
        Err(format!(
            "CRX signature verification failed for extension {expected_id}"
        ))
    }
}

pub(crate) struct CrxHeader<'a>(pub(crate) &'a [u8]);

impl<'a> CrxHeader<'a> {
    pub(crate) fn zip_offset(bytes: &[u8]) -> Result<usize, String> {
        let Some((header, _)) = bytes.split_first_chunk::<16>() else {
            return Err("not a crx (bad magic)".into());
        };
        if &header[0..4] != b"Cr24" {
            return Err("not a crx (bad magic)".into());
        }
        match u32::from_le_bytes([header[4], header[5], header[6], header[7]]) {
            3 => {
                let len =
                    u32::from_le_bytes([header[8], header[9], header[10], header[11]]) as usize;
                12usize
                    .checked_add(len)
                    .filter(|offset| *offset <= bytes.len())
                    .ok_or_else(|| "crx3 header length out of range".to_string())
            }
            2 => {
                let pk_len =
                    u32::from_le_bytes([header[8], header[9], header[10], header[11]]) as usize;
                let sig_len =
                    u32::from_le_bytes([header[12], header[13], header[14], header[15]]) as usize;
                16usize
                    .checked_add(pk_len)
                    .and_then(|offset| offset.checked_add(sig_len))
                    .filter(|offset| *offset <= bytes.len())
                    .ok_or_else(|| "crx2 header length out of range".to_string())
            }
            version => Err(format!("unsupported crx version {version}")),
        }
    }

    pub(crate) fn split_v3(bytes: &'a [u8]) -> Result<(Self, &'a [u8]), String> {
        let Some((header, _)) = bytes.split_first_chunk::<12>() else {
            return Err("not a crx (bad magic)".into());
        };
        if &header[0..4] != b"Cr24" {
            return Err("not a crx (bad magic)".into());
        }
        let version = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
        if version != 3 {
            return Err(format!(
                "crx version {version} is not supported for verified install"
            ));
        }
        let header_len =
            u32::from_le_bytes([header[8], header[9], header[10], header[11]]) as usize;
        let header_end = 12usize
            .checked_add(header_len)
            .filter(|end| *end <= bytes.len())
            .ok_or_else(|| "crx3 header length out of range".to_string())?;
        Ok((Self(&bytes[12..header_end]), &bytes[header_end..]))
    }

    pub(crate) fn parse(
        &self,
    ) -> Result<(Vec<(bool, &'a [u8], &'a [u8])>, Option<&'a [u8]>), String> {
        let mut proofs = Vec::new();
        let mut signed_header_data = None;
        for (field_num, field) in CrxProtobuf(self.0).length_fields()? {
            match field_num {
                2 => {
                    if let Some((pk, sig)) = Self::proof(field) {
                        proofs.push((true, pk, sig));
                    }
                }
                3 => {
                    if let Some((pk, sig)) = Self::proof(field) {
                        proofs.push((false, pk, sig));
                    }
                }
                10000 => signed_header_data = Some(field),
                _ => {}
            }
        }
        Ok((proofs, signed_header_data))
    }

    pub(crate) fn signed_crx_id(&self) -> Option<&'a [u8]> {
        CrxProtobuf(self.0).find_field(1)
    }

    fn proof(message: &'a [u8]) -> Option<(&'a [u8], &'a [u8])> {
        let wire = CrxProtobuf(message);
        Some((wire.find_field(1)?, wire.find_field(2)?))
    }
}

pub(crate) struct CrxProtobuf<'a>(pub(crate) &'a [u8]);

impl<'a> CrxProtobuf<'a> {
    pub(crate) fn length_fields(&self) -> Result<Vec<(u64, &'a [u8])>, String> {
        let mut out = Vec::new();
        let mut index = 0;
        while index < self.0.len() {
            let (tag, adv) = Self::varint(self.0, index).ok_or("malformed crx3 header")?;
            index += adv;
            match tag & 7 {
                0 => {
                    index += Self::varint(self.0, index)
                        .ok_or("malformed crx3 varint")?
                        .1
                }
                1 => index = Self::advance(index, 8, self.0.len())?,
                5 => index = Self::advance(index, 4, self.0.len())?,
                2 => {
                    let (len, adv) = Self::varint(self.0, index).ok_or("malformed crx3 length")?;
                    index += adv;
                    let stop = Self::advance(index, len as usize, self.0.len())?;
                    out.push((tag >> 3, &self.0[index..stop]));
                    index = stop;
                }
                _ => return Err("unsupported protobuf wire type in crx3 header".to_string()),
            }
        }
        Ok(out)
    }

    pub(crate) fn find_field(&self, field_num: u64) -> Option<&'a [u8]> {
        self.length_fields()
            .ok()?
            .into_iter()
            .find_map(|(num, bytes)| (num == field_num).then_some(bytes))
    }

    fn advance(index: usize, amount: usize, max: usize) -> Result<usize, String> {
        index
            .checked_add(amount)
            .filter(|next| *next <= max)
            .ok_or_else(|| "truncated crx3 header".to_string())
    }

    fn varint(bytes: &[u8], start: usize) -> Option<(u64, usize)> {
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

pub(crate) struct SpkiKey<'a>(pub(crate) &'a [u8]);

impl<'a> SpkiKey<'a> {
    pub(crate) fn bit_string(&self) -> Option<&'a [u8]> {
        let (outer_body, outer_rest) = Self::tlv(self.0, 0x30)?;
        if !outer_rest.is_empty() {
            return None;
        }
        let (_, after_alg) = Self::tlv(outer_body, 0x30)?;
        let (bit_string, tail) = Self::tlv(after_alg, 0x03)?;
        if !tail.is_empty() || bit_string.is_empty() || bit_string[0] != 0 {
            return None;
        }
        Some(&bit_string[1..])
    }

    pub(crate) fn verify_signature(&self, is_rsa: bool, payload: &[u8], sig: &[u8]) -> bool {
        let Some(key_bytes) = self.bit_string() else {
            return false;
        };
        if is_rsa {
            let verifier = UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, key_bytes);
            verifier.verify(payload, sig).is_ok()
        } else {
            let verifier = UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, key_bytes);
            verifier.verify(payload, sig).is_ok()
        }
    }

    fn tlv(input: &'a [u8], expected_tag: u8) -> Option<(&'a [u8], &'a [u8])> {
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
        (end <= input.len()).then(|| (&input[header_len..end], &input[end..]))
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
}

impl From<ChromeExtensionId> for String {
    fn from(id: ChromeExtensionId) -> Self {
        id.0
    }
}

impl TryFrom<&str> for ChromeExtensionId {
    type Error = String;

    fn try_from(id: &str) -> Result<Self, Self::Error> {
        let bytes = id.as_bytes();
        if bytes.len() != 32 || !bytes.iter().all(|byte| (b'a'..=b'p').contains(byte)) {
            return Err(format!("invalid extension id {id}"));
        }
        Ok(Self(id.to_string()))
    }
}

impl From<&ChromeExtensionId> for [u8; 16] {
    fn from(id: &ChromeExtensionId) -> Self {
        let bytes = id.0.as_bytes();
        let mut out = [0u8; 16];
        for i in 0..16 {
            let hi = bytes[i * 2];
            let lo = bytes[i * 2 + 1];
            out[i] = ((hi - b'a') << 4) | (lo - b'a');
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Write;

    use zip::write::SimpleFileOptions;

    use super::*;

    impl CrxArchive {
        fn make_zip() -> Vec<u8> {
            let mut buf = Vec::new();
            {
                let mut zip = zip::ZipWriter::new(Cursor::new(&mut buf));
                zip.start_file("manifest.json", SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(br#"{"name":"x","version":"1.0"}"#).unwrap();
                zip.start_file("sub/popup.html", SimpleFileOptions::default())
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
        let dir = vmux_test::TestTempDir::new("vmux-ext-crx").unwrap();
        let crx = CrxArchive::make_crx3(&CrxArchive::make_zip());
        CrxArchive::new(crx).unpack(dir.path()).unwrap();
        let manifest = fs::read_to_string(dir.join("manifest.json")).unwrap();
        assert!(manifest.contains("\"version\":\"1.0\""));
        assert!(dir.join("sub/popup.html").exists());
    }

    #[test]
    fn rejects_bad_magic() {
        let dir = vmux_test::TestTempDir::new("vmux-ext-crx-bad").unwrap();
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
            CrxHeader::zip_offset(&crx).unwrap(),
            12 + "fakeheaderbytes".len()
        );
    }

    #[test]
    fn derives_and_decodes_extension_id() {
        let id = ChromeExtensionId::from_public_key(b"PUBKEY");
        let text = id.as_str();
        assert_eq!(text.len(), 32);
        assert!(text.bytes().all(|b| (b'a'..=b'p').contains(&b)));
        let parsed = ChromeExtensionId::try_from(text).unwrap();
        assert_eq!(<[u8; 16]>::from(&parsed), <[u8; 16]>::from(&id));
    }
}

use sha2::{Digest, Sha256};

pub(crate) struct CrxHeader<'a>(pub(crate) &'a [u8]);

impl<'a> CrxHeader<'a> {
    pub(crate) fn zip_offset(bytes: &[u8]) -> Result<usize, String> {
        if bytes.len() < 16 || &bytes[0..4] != b"Cr24" {
            return Err("not a crx (bad magic)".into());
        }
        match u32::from_le_bytes(bytes[4..8].try_into().unwrap()) {
            3 => {
                let len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
                12usize
                    .checked_add(len)
                    .filter(|offset| *offset <= bytes.len())
                    .ok_or_else(|| "crx3 header length out of range".to_string())
            }
            2 => {
                let pk_len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
                let sig_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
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
        if bytes.len() < 12 || &bytes[0..4] != b"Cr24" {
            return Err("not a crx (bad magic)".into());
        }
        let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        if version != 3 {
            return Err(format!(
                "crx version {version} is not supported for verified install"
            ));
        }
        let header_len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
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
    use std::io::Write;

    use super::*;
    use crate::driver::crx::CrxArchive;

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

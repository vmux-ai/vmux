use sha2::{Digest, Sha256};

pub use crate::driver::crx::CrxArchive;

pub struct CrxHeader<'a>(pub &'a [u8]);

impl<'a> CrxHeader<'a> {
    pub fn parse(&self) -> Result<(Vec<(bool, &'a [u8], &'a [u8])>, Option<&'a [u8]>), String> {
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

    pub fn rsa_public_keys(&self) -> Vec<Vec<u8>> {
        let Ok(fields) = CrxProtobuf(self.0).length_fields() else {
            return Vec::new();
        };
        fields
            .into_iter()
            .filter(|(field_num, _)| *field_num == 2)
            .filter_map(|(_, field)| CrxProtobuf(field).find_field(1))
            .map(<[u8]>::to_vec)
            .collect()
    }

    pub fn signed_crx_id(&self) -> Option<&'a [u8]> {
        CrxProtobuf(self.0).find_field(1)
    }

    fn proof(message: &'a [u8]) -> Option<(&'a [u8], &'a [u8])> {
        let wire = CrxProtobuf(message);
        Some((wire.find_field(1)?, wire.find_field(2)?))
    }
}

pub struct CrxProtobuf<'a>(pub &'a [u8]);

impl<'a> CrxProtobuf<'a> {
    pub fn length_fields(&self) -> Result<Vec<(u64, &'a [u8])>, String> {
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

    pub fn find_field(&self, field_num: u64) -> Option<&'a [u8]> {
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

pub struct SpkiKey<'a>(pub &'a [u8]);

impl<'a> SpkiKey<'a> {
    pub fn bit_string(&self) -> Option<&'a [u8]> {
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

use std::io::{Cursor, Read};
use std::path::Path;

use ring::signature::{ECDSA_P256_SHA256_ASN1, RSA_PKCS1_2048_8192_SHA256, UnparsedPublicKey};
use sha2::{Digest, Sha256};
use vmux_path::{AtomicPublication, DirectoryTreeCreated};

pub(crate) struct CrxArchive(pub(crate) Vec<u8>);

impl CrxArchive {
    const MAX_ENTRIES: usize = 4_096;
    const MAX_FILE_BYTES: u64 = 50 * 1024 * 1024;
    const MAX_TOTAL_BYTES: u64 = 200 * 1024 * 1024;
}

pub(crate) struct UnpackCrx<'a> {
    pub(crate) archive: &'a CrxArchive,
    pub(crate) destination: &'a Path,
}

impl TryFrom<UnpackCrx<'_>> for () {
    type Error = String;

    fn try_from(request: UnpackCrx<'_>) -> Result<Self, Self::Error> {
        let offset = usize::try_from(CrxHeader(&request.archive.0))?;
        let cursor = Cursor::new(&request.archive.0[offset..]);
        let mut archive = zip::ZipArchive::new(cursor).map_err(|error| error.to_string())?;
        if archive.len() > CrxArchive::MAX_ENTRIES {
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
            let output = request.destination.join(name);
            if file.is_dir() {
                DirectoryTreeCreated::try_from(output.as_path())
                    .map_err(|error| error.to_string())?;
                continue;
            }
            if let Some(parent) = output.parent() {
                DirectoryTreeCreated::try_from(parent).map_err(|error| error.to_string())?;
            }
            let mut bytes = Vec::new();
            let mut limited = file.take(CrxArchive::MAX_FILE_BYTES + 1);
            limited
                .read_to_end(&mut bytes)
                .map_err(|error| error.to_string())?;
            if (bytes.len() as u64) > CrxArchive::MAX_FILE_BYTES {
                return Err("crx entry exceeds maximum uncompressed file size".to_string());
            }
            total_bytes = total_bytes.saturating_add(bytes.len() as u64);
            if total_bytes > CrxArchive::MAX_TOTAL_BYTES {
                return Err("crx archive exceeds maximum uncompressed size".to_string());
            }
            AtomicPublication::from((output.as_ref(), bytes.as_ref()))
                .result
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }
}

pub(crate) struct VerifiedCrxKey(pub(crate) Vec<u8>);

impl TryFrom<(&CrxArchive, &str)> for VerifiedCrxKey {
    type Error = String;

    fn try_from((archive, expected_id): (&CrxArchive, &str)) -> Result<Self, Self::Error> {
        let expected_extension_id = ChromeExtensionId::try_from(expected_id)?;
        let expected_raw_id = <[u8; 16]>::from(&expected_extension_id);
        let split = SplitCrxV3::try_from(archive.0.as_slice())?;
        let parsed = ParsedCrxHeader::try_from(split.header)?;
        let Some(signed_header_data) = parsed.signed_header_data else {
            return Err("crx3 header missing signed_header_data".to_string());
        };
        let header_crx_id = CrxProtobufFields::try_from(CrxProtobuf(signed_header_data))
            .ok()
            .and_then(|fields| {
                fields
                    .0
                    .into_iter()
                    .find_map(|(num, bytes)| (num == 1).then_some(bytes))
            })
            .ok_or_else(|| "crx3 signed_header_data missing crx_id".to_string())?;
        if header_crx_id != expected_raw_id {
            return Err(format!(
                "crx3 signed crx_id does not match extension {expected_id}"
            ));
        }
        let signed_len = u32::try_from(signed_header_data.len())
            .map_err(|_| "crx3 signed_header_data too large".to_string())?;
        let mut payload = Vec::with_capacity(16 + 4 + signed_header_data.len() + split.zip.len());
        payload.extend_from_slice(b"CRX3 SignedData\x00");
        payload.extend_from_slice(&signed_len.to_le_bytes());
        payload.extend_from_slice(signed_header_data);
        payload.extend_from_slice(split.zip);

        for (is_rsa, public_key, signature_bytes) in parsed.proofs {
            if ChromeExtensionId::from(public_key).as_ref() != expected_id {
                continue;
            }
            if bool::from(SpkiVerification {
                key: SpkiKey(public_key),
                is_rsa,
                payload: &payload,
                signature: signature_bytes,
            }) {
                return Ok(Self(public_key.to_vec()));
            }
        }
        Err(format!(
            "CRX signature verification failed for extension {expected_id}"
        ))
    }
}

pub(crate) struct CrxHeader<'a>(pub(crate) &'a [u8]);

impl TryFrom<CrxHeader<'_>> for usize {
    type Error = String;

    fn try_from(header_bytes: CrxHeader<'_>) -> Result<Self, Self::Error> {
        let bytes = header_bytes.0;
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
}

struct SplitCrxV3<'a> {
    header: CrxHeader<'a>,
    zip: &'a [u8],
}

impl<'a> TryFrom<&'a [u8]> for SplitCrxV3<'a> {
    type Error = String;

    fn try_from(bytes: &'a [u8]) -> Result<Self, Self::Error> {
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
        Ok(Self {
            header: CrxHeader(&bytes[12..header_end]),
            zip: &bytes[header_end..],
        })
    }
}

struct ParsedCrxHeader<'a> {
    proofs: Vec<(bool, &'a [u8], &'a [u8])>,
    signed_header_data: Option<&'a [u8]>,
}

impl<'a> TryFrom<CrxHeader<'a>> for ParsedCrxHeader<'a> {
    type Error = String;

    fn try_from(header: CrxHeader<'a>) -> Result<Self, Self::Error> {
        let mut proofs = Vec::new();
        let mut signed_header_data = None;
        for (field_num, field) in CrxProtobufFields::try_from(CrxProtobuf(header.0))?.0 {
            match field_num {
                2 | 3 => {
                    if let Ok(wire) = CrxProtobufFields::try_from(CrxProtobuf(field)) {
                        let pk = wire
                            .0
                            .iter()
                            .find_map(|&(num, bytes)| (num == 1).then_some(bytes));
                        let sig = wire
                            .0
                            .iter()
                            .find_map(|&(num, bytes)| (num == 2).then_some(bytes));
                        if let (Some(pk), Some(sig)) = (pk, sig) {
                            proofs.push((field_num == 2, pk, sig));
                        }
                    }
                }
                10000 => signed_header_data = Some(field),
                _ => {}
            }
        }
        Ok(Self {
            proofs,
            signed_header_data,
        })
    }
}

struct CrxProtobuf<'a>(&'a [u8]);

struct CrxProtobufFields<'a>(Vec<(u64, &'a [u8])>);

struct VarintDecoded(Option<(u64, usize)>);

impl From<(&[u8], usize)> for VarintDecoded {
    fn from((bytes, start): (&[u8], usize)) -> Self {
        let mut value = 0u64;
        let mut shift = 0u32;
        let mut index = start;
        loop {
            let Some(&byte) = bytes.get(index) else {
                return Self(None);
            };
            index += 1;
            value |= ((byte & 0x7f) as u64) << shift;
            if byte & 0x80 == 0 {
                return Self(Some((value, index - start)));
            }
            shift += 7;
            if shift >= 64 {
                return Self(None);
            }
        }
    }
}

impl<'a> TryFrom<CrxProtobuf<'a>> for CrxProtobufFields<'a> {
    type Error = String;

    fn try_from(proto: CrxProtobuf<'a>) -> Result<Self, Self::Error> {
        let bytes = proto.0;
        let mut out = Vec::new();
        let mut index = 0;
        while index < bytes.len() {
            let (tag, adv) = VarintDecoded::from((bytes, index))
                .0
                .ok_or("malformed crx3 header")?;
            index += adv;
            match tag & 7 {
                0 => {
                    index += VarintDecoded::from((bytes, index))
                        .0
                        .ok_or("malformed crx3 varint")?
                        .1;
                }
                1 => {
                    index = index
                        .checked_add(8)
                        .filter(|next| *next <= bytes.len())
                        .ok_or_else(|| "truncated crx3 header".to_string())?;
                }
                5 => {
                    index = index
                        .checked_add(4)
                        .filter(|next| *next <= bytes.len())
                        .ok_or_else(|| "truncated crx3 header".to_string())?;
                }
                2 => {
                    let (len, adv) = VarintDecoded::from((bytes, index))
                        .0
                        .ok_or("malformed crx3 length")?;
                    index += adv;
                    let stop = index
                        .checked_add(len as usize)
                        .filter(|next| *next <= bytes.len())
                        .ok_or_else(|| "truncated crx3 header".to_string())?;
                    out.push((tag >> 3, &bytes[index..stop]));
                    index = stop;
                }
                _ => return Err("unsupported protobuf wire type in crx3 header".to_string()),
            }
        }
        Ok(Self(out))
    }
}

struct SpkiKey<'a>(&'a [u8]);

struct Asn1Tlv<'a>(Option<(&'a [u8], &'a [u8])>);

impl<'a> From<(&'a [u8], u8)> for Asn1Tlv<'a> {
    fn from((input, expected_tag): (&'a [u8], u8)) -> Self {
        let Some(&first) = input.first() else {
            return Self(None);
        };
        if first != expected_tag {
            return Self(None);
        }
        let Some(&first_len) = input.get(1) else {
            return Self(None);
        };
        let (len, header_len) = if first_len & 0x80 == 0 {
            (first_len as usize, 2usize)
        } else {
            let count = (first_len & 0x7f) as usize;
            if count == 0 || count > 4 || input.len() < 2 + count {
                return Self(None);
            }
            let mut len = 0usize;
            for &byte in &input[2..2 + count] {
                len = (len << 8) | (byte as usize);
            }
            (len, 2 + count)
        };
        let Some(end) = header_len.checked_add(len) else {
            return Self(None);
        };
        Self((end <= input.len()).then(|| (&input[header_len..end], &input[end..])))
    }
}

struct SpkiVerification<'a> {
    key: SpkiKey<'a>,
    is_rsa: bool,
    payload: &'a [u8],
    signature: &'a [u8],
}

impl From<SpkiVerification<'_>> for bool {
    fn from(req: SpkiVerification<'_>) -> Self {
        let Some((outer_body, outer_rest)) = Asn1Tlv::from((req.key.0, 0x30)).0 else {
            return false;
        };
        if !outer_rest.is_empty() {
            return false;
        }
        let Some((_, after_alg)) = Asn1Tlv::from((outer_body, 0x30)).0 else {
            return false;
        };
        let Some((bit_string, tail)) = Asn1Tlv::from((after_alg, 0x03)).0 else {
            return false;
        };
        if !tail.is_empty() || bit_string.is_empty() || bit_string[0] != 0 {
            return false;
        }
        let key_bytes = &bit_string[1..];
        if req.is_rsa {
            let verifier = UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, key_bytes);
            verifier.verify(req.payload, req.signature).is_ok()
        } else {
            let verifier = UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, key_bytes);
            verifier.verify(req.payload, req.signature).is_ok()
        }
    }
}

pub struct ChromeExtensionId(String);

impl From<&[u8]> for ChromeExtensionId {
    fn from(public_key: &[u8]) -> Self {
        let digest = Sha256::digest(public_key);
        let mut id = String::with_capacity(32);
        for byte in &digest[..16] {
            id.push((b'a' + (byte >> 4)) as char);
            id.push((b'a' + (byte & 0x0f)) as char);
        }
        Self(id)
    }
}

impl AsRef<str> for ChromeExtensionId {
    fn as_ref(&self) -> &str {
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
        let dir = vmux_test::TempDir::new("vmux-ext-crx").unwrap();
        let crx = CrxArchive(CrxArchive::make_crx3(&CrxArchive::make_zip()));
        <()>::try_from(UnpackCrx {
            archive: &crx,
            destination: dir.path(),
        })
        .unwrap();
        let manifest = fs::read_to_string(dir.join("manifest.json")).unwrap();
        assert!(manifest.contains("\"version\":\"1.0\""));
        assert!(dir.join("sub/popup.html").exists());
    }

    #[test]
    fn rejects_bad_magic() {
        let dir = vmux_test::TempDir::new("vmux-ext-crx-bad").unwrap();
        let crx = CrxArchive(b"NOPExxxxxxxxxxxx".to_vec());
        assert!(
            <()>::try_from(UnpackCrx {
                archive: &crx,
                destination: dir.path(),
            })
            .is_err()
        );
    }

    #[test]
    fn computes_crx3_offset() {
        let crx = CrxArchive::make_crx3(&CrxArchive::make_zip());
        assert_eq!(
            usize::try_from(CrxHeader(&crx)).unwrap(),
            12 + "fakeheaderbytes".len()
        );
    }

    #[test]
    fn derives_and_decodes_extension_id() {
        let id = ChromeExtensionId::from(b"PUBKEY".as_slice());
        let text = id.as_ref();
        assert_eq!(text.len(), 32);
        assert!(text.bytes().all(|b| (b'a'..=b'p').contains(&b)));
        let parsed = ChromeExtensionId::try_from(text).unwrap();
        assert_eq!(<[u8; 16]>::from(&parsed), <[u8; 16]>::from(&id));
    }
}

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, Metadata};
use std::path::{Component, Path};
use std::str;
use std::time::UNIX_EPOCH;

use ring::rand::{SecureRandom, SystemRandom};
use ring::{aead, digest, hmac};
use ron::ser::{self, PrettyConfig};
use serde::{Deserialize, Serialize};
use vmux_path::{AtomicEncoded, AtomicPublication};
use zeroize::Zeroizing;

use super::files::VaultFile;
use super::repository::{EncryptedWorktree, VaultRepositoryPath};
use super::sync::{LocalPath, ManagedPath};

pub(super) const FORMAT_VERSION: u32 = 1;
pub(super) const MANIFEST_VERSION: u32 = 3;
pub(crate) const MANIFEST_FILE: &str = "vault.ron";
pub(crate) const INDEX_FILE: &str = "index.enc";
pub(crate) const OBJECTS_DIR: &str = "objects";
pub(super) const KEY_LEN: usize = 32;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum EntryKind {
    File,
    Symlink,
}

impl From<(EntryKind, u32, &[u8])> for Hex {
    fn from((kind, mode, data): (EntryKind, u32, &[u8])) -> Self {
        let mut context = digest::Context::new(&digest::SHA256);
        context.update(match kind {
            EntryKind::File => b"file\0",
            EntryKind::Symlink => b"symlink\0",
        });
        context.update(&mode.to_be_bytes());
        context.update(data);
        Self::from(context.finish().as_ref())
    }
}

pub(super) struct VaultCrypto<'a> {
    pub(super) key: &'a [u8],
    pub(super) aad: &'a [u8],
    pub(super) payload: &'a [u8],
}

impl VaultCrypto<'_> {
    const INDEX_AAD: &'static [u8] = b"vmux-vault-index-v1";
    const OBJECT_AAD_PREFIX: &'static [u8] = b"vmux-vault-object-v1\0";
}

impl<'a> TryFrom<&'a [u8]> for VaultCrypto<'a> {
    type Error = String;

    fn try_from(key: &'a [u8]) -> Result<Self, String> {
        if key.len() != KEY_LEN {
            return Err("Vault encryption key has an invalid length".to_string());
        }
        Ok(Self {
            key,
            aad: &[],
            payload: &[],
        })
    }
}

impl TryFrom<VaultCrypto<'_>> for Vec<u8> {
    type Error = String;

    fn try_from(crypto: VaultCrypto<'_>) -> Result<Self, String> {
        if crypto.key.len() != KEY_LEN {
            return Err("Vault encryption key has an invalid length".to_string());
        }
        let mut nonce = [0_u8; aead::NONCE_LEN];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| "failed to generate Vault nonce".to_string())?;
        let unbound = aead::UnboundKey::new(&aead::AES_256_GCM, crypto.key)
            .map_err(|_| "invalid Vault encryption key".to_string())?;
        let key = aead::LessSafeKey::new(unbound);
        let mut encrypted = crypto.payload.to_vec();
        key.seal_in_place_append_tag(
            aead::Nonce::assume_unique_for_key(nonce),
            aead::Aad::from(crypto.aad),
            &mut encrypted,
        )
        .map_err(|_| "failed to encrypt Vault data".to_string())?;
        let mut output = nonce.to_vec();
        output.extend_from_slice(&encrypted);
        Ok(output)
    }
}

impl TryFrom<VaultCrypto<'_>> for Zeroizing<Vec<u8>> {
    type Error = String;

    fn try_from(crypto: VaultCrypto<'_>) -> Result<Self, String> {
        if crypto.key.len() != KEY_LEN {
            return Err("Vault encryption key has an invalid length".to_string());
        }
        if crypto.payload.len() < aead::NONCE_LEN + aead::AES_256_GCM.tag_len() {
            return Err("encrypted Vault data is truncated".to_string());
        }
        let nonce = <[u8; aead::NONCE_LEN]>::try_from(&crypto.payload[..aead::NONCE_LEN])
            .map_err(|_| "invalid Vault nonce".to_string())?;
        let unbound = aead::UnboundKey::new(&aead::AES_256_GCM, crypto.key)
            .map_err(|_| "invalid Vault encryption key".to_string())?;
        let key = aead::LessSafeKey::new(unbound);
        let mut data = Zeroizing::new(crypto.payload[aead::NONCE_LEN..].to_vec());
        let plaintext = key
            .open_in_place(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::from(crypto.aad),
                &mut data,
            )
            .map_err(|_| "Vault data could not be decrypted or was modified".to_string())?;
        Ok(Zeroizing::new(plaintext.to_vec()))
    }
}

impl From<(&VaultCrypto<'_>, &str)> for Hex {
    fn from((crypto, path): (&VaultCrypto<'_>, &str)) -> Self {
        let key = hmac::Key::new(hmac::HMAC_SHA256, crypto.key);
        Self::from(hmac::sign(&key, path.as_bytes()).as_ref())
    }
}

pub(crate) struct Hex(String);

impl TryFrom<usize> for Hex {
    type Error = String;

    fn try_from(bytes: usize) -> Result<Self, String> {
        let mut value = vec![0_u8; bytes];
        SystemRandom::new()
            .fill(&mut value)
            .map_err(|_| "failed to generate secure random data".to_string())?;
        Ok(Self::from(value.as_slice()))
    }
}

impl From<&[u8]> for Hex {
    fn from(bytes: &[u8]) -> Self {
        let digits = b"0123456789abcdef";
        let mut output = String::with_capacity(bytes.len() * 2);
        for byte in bytes {
            output.push(digits[(byte >> 4) as usize] as char);
            output.push(digits[(byte & 0x0f) as usize] as char);
        }
        Self(output)
    }
}

impl From<Hex> for String {
    fn from(hex: Hex) -> Self {
        hex.0
    }
}

pub(super) struct HexBytes(Vec<u8>);

impl TryFrom<&str> for HexBytes {
    type Error = String;

    fn try_from(source: &str) -> Result<Self, Self::Error> {
        if !source.len().is_multiple_of(2) {
            return Err("invalid hexadecimal data".to_string());
        }
        let mut bytes = Vec::with_capacity(source.len() / 2);
        for pair in source.as_bytes().chunks_exact(2) {
            let high = match pair[0] {
                b'0'..=b'9' => pair[0] - b'0',
                b'a'..=b'f' => pair[0] - b'a' + 10,
                _ => return Err("invalid hexadecimal data".to_string()),
            };
            let low = match pair[1] {
                b'0'..=b'9' => pair[1] - b'0',
                b'a'..=b'f' => pair[1] - b'a' + 10,
                _ => return Err("invalid hexadecimal data".to_string()),
            };
            bytes.push((high << 4) | low);
        }
        Ok(Self(bytes))
    }
}

impl From<HexBytes> for Vec<u8> {
    fn from(bytes: HexBytes) -> Self {
        bytes.0
    }
}

pub(crate) struct SnapshotPath<'a>(pub(crate) &'a str);

impl TryFrom<SnapshotPath<'_>> for () {
    type Error = String;

    fn try_from(snapshot_path: SnapshotPath<'_>) -> Result<Self, String> {
        let path = Path::new(snapshot_path.0);
        if path.as_os_str().is_empty()
            || path.is_absolute()
            || path
                .components()
                .any(|component| !matches!(component, Component::Normal(_)))
            || bool::from(ManagedPath {
                path,
                include_suffixes: false,
            })
        {
            return Err("encrypted Vault contains an unsafe path".to_string());
        }
        Ok(())
    }
}

impl<'a> TryFrom<(SnapshotPath<'a>, &[u8])> for SnapshotPath<'a> {
    type Error = String;

    fn try_from((path, target): (SnapshotPath<'a>, &[u8])) -> Result<Self, String> {
        let target_str = str::from_utf8(target)
            .map_err(|_| "Vault symlink target must be valid UTF-8".to_string())?;
        let target_path = Path::new(target_str);
        if target_str.is_empty() || target_path.is_absolute() {
            return Err("Vault symlink target must stay inside Vault root".to_string());
        }
        let mut depth: isize = Path::new(path.0)
            .parent()
            .map(|p| p.components().count() as isize)
            .unwrap_or(0);
        let mut seen_normal = false;
        for component in target_path.components() {
            match component {
                Component::Normal(_) => {
                    seen_normal = true;
                    depth += 1;
                }
                Component::CurDir => {}
                Component::ParentDir => {
                    if seen_normal {
                        return Err(
                            "Vault symlink target cannot traverse parent after path segment"
                                .to_string(),
                        );
                    }
                    depth -= 1;
                    if depth < 0 {
                        return Err("Vault symlink target escapes Vault root".to_string());
                    }
                }
                _ => return Err("Vault symlink target must stay inside Vault root".to_string()),
            }
        }
        Ok(path)
    }
}

pub(crate) struct FileTimestamp<'a>(pub(crate) &'a Metadata);

impl From<FileTimestamp<'_>> for (u64, u32) {
    fn from(timestamp: FileTimestamp<'_>) -> Self {
        timestamp
            .0
            .modified()
            .ok()
            .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
            .map(|duration| (duration.as_secs(), duration.subsec_nanos()))
            .unwrap_or_default()
    }
}

#[derive(Clone, Debug)]
pub(crate) struct LocalEntry {
    pub(crate) kind: EntryKind,
    pub(crate) mode: u32,
    pub(crate) size: u64,
    pub(crate) modified_secs: u64,
    pub(crate) modified_nanos: u32,
    pub(crate) data: Vec<u8>,
    pub(crate) digest: String,
}

impl PartialEq for LocalEntry {
    fn eq(&self, other: &Self) -> bool {
        self.digest == other.digest && self.kind == other.kind && self.mode == other.mode
    }
}

impl From<(&LocalEntry, Vec<u8>)> for LocalEntry {
    fn from((base, data): (&LocalEntry, Vec<u8>)) -> Self {
        let mut entry = base.clone();
        entry.size = data.len() as u64;
        (entry.modified_secs, entry.modified_nanos) = (0, 0);
        entry.digest = Hex::from((entry.kind, entry.mode, data.as_slice())).0;
        entry.data = data;
        entry
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct LocalFingerprint {
    pub(crate) kind: EntryKind,
    pub(crate) mode: u32,
    pub(crate) size: u64,
    pub(crate) modified_secs: u64,
    pub(crate) modified_nanos: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct RemoteManifest {
    pub(crate) version: u32,
    pub(crate) cipher: String,
    pub(crate) vault_id: String,
    pub(crate) index: String,
}

#[derive(Debug, Deserialize, Serialize)]
struct EncryptedIndex {
    version: u32,
    files: Vec<EncryptedIndexEntry>,
}

#[derive(Debug, Deserialize, Serialize)]
struct EncryptedIndexEntry {
    path: String,
    object: String,
    digest: String,
    kind: EntryKind,
    mode: u32,
}

#[derive(Debug, Deserialize, Serialize)]
pub(super) struct LocalState {
    pub(super) version: u32,
    pub(super) files: Vec<LocalStateEntry>,
}

#[derive(Debug, Deserialize, Serialize)]
pub(super) struct LocalStateEntry {
    pub(super) path: String,
    pub(super) digest: String,
    pub(super) kind: EntryKind,
    pub(super) mode: u32,
    #[serde(default)]
    pub(super) data: Option<Vec<u8>>,
    #[serde(default)]
    pub(super) size: u64,
    #[serde(default)]
    pub(super) modified_secs: u64,
    #[serde(default)]
    pub(super) modified_nanos: u32,
}

pub(super) struct EncryptedSnapshotWriter<'a> {
    pub(super) root: &'a Path,
    pub(super) vault_id: &'a str,
    pub(super) key: &'a [u8],
    pub(super) files: &'a BTreeMap<String, LocalEntry>,
    pub(super) previous: Option<&'a BTreeMap<String, LocalEntry>>,
}

impl TryFrom<EncryptedSnapshotWriter<'_>> for () {
    type Error = String;

    fn try_from(writer: EncryptedSnapshotWriter<'_>) -> Result<Self, String> {
        let repository = writer.root;
        let vault = VaultRepositoryPath::from(repository);
        let crypto = VaultCrypto::try_from(writer.key)?;
        let unchanged_all = writer.previous.is_some_and(|previous| {
            previous.len() == writer.files.len()
                && previous
                    .iter()
                    .all(|(path, entry)| Some(entry) == writer.files.get(path))
        });
        if unchanged_all
            && repository.join(MANIFEST_FILE).is_file()
            && repository.join(INDEX_FILE).is_file()
            && RemoteManifest::try_from(&vault)
                .is_ok_and(|manifest| manifest.version == MANIFEST_VERSION)
        {
            return <()>::try_from(EncryptedWorktree(repository));
        }
        let objects = repository.join(OBJECTS_DIR);
        fs::create_dir_all(&objects).map_err(|error| error.to_string())?;
        let mut index_files = Vec::with_capacity(writer.files.len());
        let mut retained = BTreeSet::new();
        for (path, entry) in writer.files {
            <()>::try_from(SnapshotPath(path))?;
            let object = String::from(Hex::from((&crypto, path.as_str())));
            retained.insert(object.clone());
            let object_path = objects.join(&object);
            let unchanged = writer
                .previous
                .and_then(|files| files.get(path))
                .is_some_and(|old| old == entry)
                && object_path.is_file();
            if !unchanged {
                let aad = [VaultCrypto::OBJECT_AAD_PREFIX, path.as_bytes()].concat();
                let encrypted = Vec::try_from(VaultCrypto {
                    key: writer.key,
                    aad: &aad,
                    payload: &entry.data,
                })?;
                AtomicPublication::from((object_path.as_ref(), encrypted.as_ref()))
                    .result
                    .map_err(|error| error.to_string())?;
            }
            index_files.push(EncryptedIndexEntry {
                path: path.clone(),
                object,
                digest: entry.digest.clone(),
                kind: entry.kind,
                mode: entry.mode,
            });
        }
        for entry in fs::read_dir(&objects)
            .map_err(|error| error.to_string())?
            .flatten()
        {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !retained.contains(&name) {
                <()>::try_from(LocalPath(&entry.path()))?;
            }
        }
        let index = EncryptedIndex {
            version: FORMAT_VERSION,
            files: index_files,
        };
        let index_source = ser::to_string(&index)
            .map_err(|error| error.to_string())?
            .into_bytes();
        let encrypted_index = Vec::try_from(VaultCrypto {
            key: writer.key,
            aad: VaultCrypto::INDEX_AAD,
            payload: &index_source,
        })?;
        AtomicPublication::from((
            (repository.join(INDEX_FILE)).as_ref(),
            encrypted_index.as_ref(),
        ))
        .result
        .map_err(|error| error.to_string())?;
        let manifest = RemoteManifest {
            version: MANIFEST_VERSION,
            cipher: "AES-256-GCM".to_string(),
            vault_id: writer.vault_id.to_string(),
            index: INDEX_FILE.to_string(),
        };
        AtomicEncoded::try_from((
            repository.join(MANIFEST_FILE).as_path(),
            &manifest,
            |manifest: &RemoteManifest| {
                ser::to_string_pretty(manifest, PrettyConfig::new())
                    .map(|source| format!("{source}\n"))
            },
        ))
        .map(|_| ())
        .map_err(|error| error.to_string())?;
        <()>::try_from(EncryptedWorktree(repository))
    }
}

pub(super) struct EncryptedSnapshotReader<'a> {
    pub(super) root: &'a Path,
    pub(super) key: &'a [u8],
}

impl TryFrom<EncryptedSnapshotReader<'_>> for (RemoteManifest, BTreeMap<String, LocalEntry>) {
    type Error = String;

    fn try_from(reader: EncryptedSnapshotReader<'_>) -> Result<Self, String> {
        let vault = VaultRepositoryPath::from(reader.root);
        let crypto = VaultCrypto::try_from(reader.key)?;
        let manifest = RemoteManifest::try_from(&vault)?;
        let encrypted_index = Vec::try_from(VaultFile(&reader.root.join(&manifest.index)))
            .map_err(|error| format!("failed to read encrypted Vault index: {error}"))?;
        let index_source = Zeroizing::<Vec<u8>>::try_from(VaultCrypto {
            key: reader.key,
            aad: VaultCrypto::INDEX_AAD,
            payload: &encrypted_index,
        })?;
        let index_source = str::from_utf8(&index_source)
            .map_err(|error| format!("invalid encrypted Vault index: {error}"))?;
        let index = ron::from_str::<EncryptedIndex>(index_source)
            .map_err(|error| format!("invalid encrypted Vault index: {error}"))?;
        if index.version != FORMAT_VERSION {
            return Err(format!(
                "unsupported encrypted Vault index {}",
                index.version
            ));
        }
        let mut files = BTreeMap::new();
        for file in index.files {
            <()>::try_from(SnapshotPath(&file.path))?;
            if file.object != String::from(Hex::from((&crypto, file.path.as_str()))) {
                return Err(format!("encrypted Vault object mismatch for {}", file.path));
            }
            let encrypted =
                Vec::try_from(VaultFile(&reader.root.join(OBJECTS_DIR).join(&file.object)))
                    .map_err(|error| format!("missing encrypted Vault object: {error}"))?;
            let aad = [VaultCrypto::OBJECT_AAD_PREFIX, file.path.as_bytes()].concat();
            let data = Zeroizing::<Vec<u8>>::try_from(VaultCrypto {
                key: reader.key,
                aad: &aad,
                payload: &encrypted,
            })?
            .to_vec();
            if String::from(Hex::from((file.kind, file.mode, data.as_slice()))) != file.digest {
                return Err(format!(
                    "encrypted Vault object failed integrity check: {}",
                    file.path
                ));
            }
            let entry = LocalEntry {
                kind: file.kind,
                mode: file.mode,
                size: data.len() as u64,
                modified_secs: 0,
                modified_nanos: 0,
                data,
                digest: file.digest,
            };
            if files.insert(file.path.clone(), entry).is_some() {
                return Err(format!("duplicate encrypted Vault path: {}", file.path));
            }
        }
        Ok((manifest, files))
    }
}

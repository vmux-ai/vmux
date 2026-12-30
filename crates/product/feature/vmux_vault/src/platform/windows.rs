use core::ffi::c_void;
use std::env;
use std::ffi::OsString;
use std::fs::{self, Metadata};
use std::io;
use std::os::windows::fs::{symlink_dir, symlink_file};
use std::path::{Path, PathBuf};
use std::ptr;
use std::slice;
use std::str;

use ring::rand::{SecureRandom, SystemRandom};
use zeroize::Zeroizing;

use super::{
    CloudStorageQuery, CreatedSymlink, CreatedVaultKeyContext, FileMode, GeneratedVaultKey,
    HostDeviceName, SymlinkTarget, VaultEnvConfig, VaultKeyContext, VaultKeyObserved, VaultKeyRead,
    VaultKeyWritten, WindowsCloudRoots,
};
use crate::storage::keys::{KeyWriteReceipt, LOCKED, VaultCredentialTarget, VaultKeyBlob};

const CRED_TYPE_GENERIC: u32 = 1;
const CRED_PERSIST_LOCAL_MACHINE: u32 = 2;
const ERROR_NOT_FOUND: i32 = 1168;

#[repr(C)]
struct FileTime {
    _dw_low_date_time: u32,
    _dw_high_date_time: u32,
}

#[repr(C)]
struct CredentialW {
    _flags: u32,
    _kind: u32,
    _target_name: *mut u16,
    _comment: *mut u16,
    _last_written: FileTime,
    credential_blob_size: u32,
    credential_blob: *mut u8,
    _persist: u32,
    _attribute_count: u32,
    _attributes: *mut c_void,
    _target_alias: *mut u16,
    _user_name: *mut u16,
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn CredReadW(
        target_name: *const u16,
        kind: u32,
        flags: u32,
        credential: *mut *mut CredentialW,
    ) -> i32;

    fn CredWriteW(credential: *const CredentialW, flags: u32) -> i32;

    fn CredFree(buffer: *mut c_void);
}

struct WideNullString(Vec<u16>);

impl TryFrom<&str> for WideNullString {
    type Error = String;

    fn try_from(value: &str) -> Result<Self, String> {
        if value.contains('\0') {
            return Err("Windows credential string contains interior nul".to_string());
        }
        let mut units: Vec<u16> = value.encode_utf16().collect();
        units.push(0);
        Ok(Self(units))
    }
}

struct CredHandle(*mut CredentialW);

impl Drop for CredHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CredFree(self.0.cast());
            }
        }
    }
}

#[derive(Clone)]
pub(crate) struct WindowsKeyContext {
    service: String,
}

struct WindowsCredentialStore {
    target: WideNullString,
    user: WideNullString,
}

impl TryFrom<(&str, &str)> for WindowsCredentialStore {
    type Error = String;

    fn try_from((service, vault_id): (&str, &str)) -> Result<Self, String> {
        let target = VaultCredentialTarget {
            service: service.to_string(),
            vault_id: vault_id.to_string(),
        };
        let target_name = String::try_from(&target)?;
        Ok(Self {
            target: WideNullString::try_from(target_name.as_str())?,
            user: WideNullString::try_from(target.vault_id.trim())?,
        })
    }
}

impl TryFrom<&WindowsCredentialStore> for Option<Zeroizing<Vec<u8>>> {
    type Error = String;

    fn try_from(store: &WindowsCredentialStore) -> Result<Self, String> {
        let mut raw_ptr: *mut CredentialW = ptr::null_mut();
        let ok = unsafe { CredReadW(store.target.0.as_ptr(), CRED_TYPE_GENERIC, 0, &mut raw_ptr) };
        if ok == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_NOT_FOUND) {
                return Ok(None);
            }
            return Err(format!(
                "failed to read Windows Credential Manager: {error}"
            ));
        }
        let handle = CredHandle(raw_ptr);
        if handle.0.is_null() {
            return Ok(None);
        }
        let cred = unsafe { &*handle.0 };
        if cred.credential_blob.is_null() || cred.credential_blob_size == 0 {
            return Err("Windows Credential Manager entry is empty".to_string());
        }
        let bytes = unsafe {
            slice::from_raw_parts(cred.credential_blob, cred.credential_blob_size as usize)
        };
        Ok(Some(Zeroizing::new(bytes.to_vec())))
    }
}

struct WindowsEnvVar(&'static str);

impl From<WindowsEnvVar> for Option<OsString> {
    fn from(var: WindowsEnvVar) -> Self {
        env::var_os(var.0)
    }
}

impl From<WindowsEnvVar> for Option<String> {
    fn from(var: WindowsEnvVar) -> Self {
        Option::<OsString>::from(var).and_then(|value| value.into_string().ok())
    }
}

impl From<&Metadata> for FileMode {
    fn from(metadata: &Metadata) -> Self {
        Self(if metadata.permissions().readonly() {
            0o444
        } else {
            0o644
        })
    }
}

impl TryFrom<&Path> for SymlinkTarget {
    type Error = String;

    fn try_from(path: &Path) -> Result<Self, String> {
        let target = fs::read_link(path).map_err(|error| error.to_string())?;
        let text = target
            .to_str()
            .ok_or_else(|| "Vault symlink target is not valid UTF-8".to_string())?;
        Ok(Self(text.replace('\\', "/").into_bytes()))
    }
}

impl TryFrom<(&Path, &[u8])> for CreatedSymlink {
    type Error = String;

    fn try_from((path, target): (&Path, &[u8])) -> Result<Self, String> {
        let target_str = str::from_utf8(target)
            .map_err(|_| "Vault symlink target is not valid UTF-8".to_string())?;
        let normalized = target_str.replace('/', r"\");
        let target_path = Path::new(&normalized);
        let is_dir = path
            .parent()
            .map(|parent| parent.join(target_path))
            .is_some_and(|resolved| resolved.is_dir());
        let result = if is_dir {
            symlink_dir(target_path, path)
        } else {
            symlink_file(target_path, path)
        };
        result.map(Self).map_err(|error| error.to_string())
    }
}

impl From<()> for HostDeviceName {
    fn from((): ()) -> Self {
        Self(
            Option::<String>::from(WindowsEnvVar("COMPUTERNAME"))
                .or_else(|| Option::<String>::from(WindowsEnvVar("HOSTNAME")))
                .map(|device| device.trim().to_string())
                .filter(|device| !device.is_empty()),
        )
    }
}

impl From<()> for VaultEnvConfig {
    fn from((): ()) -> Self {
        Self {
            home_dir: vmux_path::UserHome::current().map(PathBuf::from),
            onedrive: Option::<OsString>::from(WindowsEnvVar("OneDrive")).map(PathBuf::from),
            onedrive_commercial: Option::<OsString>::from(WindowsEnvVar("OneDriveCommercial"))
                .map(PathBuf::from),
            onedrive_consumer: Option::<OsString>::from(WindowsEnvVar("OneDriveConsumer"))
                .map(PathBuf::from),
        }
    }
}

impl From<CloudStorageQuery<'_>> for Vec<PathBuf> {
    fn from(CloudStorageQuery(provider, env): CloudStorageQuery<'_>) -> Self {
        Vec::from(WindowsCloudRoots(provider, env))
            .into_iter()
            .filter(|root| root.is_dir())
            .collect()
    }
}

impl From<PathBuf> for CreatedVaultKeyContext {
    fn from(_application_data: PathBuf) -> Self {
        Self(WindowsKeyContext {
            service: vmux_profile::Product::keychain_service().to_string(),
        })
    }
}

impl TryFrom<(&VaultKeyContext, &str)> for VaultKeyRead {
    type Error = String;

    fn try_from((context, vault_id): (&VaultKeyContext, &str)) -> Result<Self, String> {
        let store = WindowsCredentialStore::try_from((context.service.as_str(), vault_id))?;
        let raw =
            Option::<Zeroizing<Vec<u8>>>::try_from(&store)?.ok_or_else(|| LOCKED.to_string())?;
        let blob = VaultKeyBlob::try_from(raw.as_slice())?;
        Self::try_from((&blob, vault_id))
    }
}

impl TryFrom<(&VaultKeyContext, &str)> for VaultKeyObserved {
    type Error = String;

    fn try_from((context, vault_id): (&VaultKeyContext, &str)) -> Result<Self, String> {
        let store = WindowsCredentialStore::try_from((context.service.as_str(), vault_id))?;
        let Some(raw) = Option::<Zeroizing<Vec<u8>>>::try_from(&store)? else {
            return Ok(Self(None));
        };
        let blob = VaultKeyBlob::try_from(raw.as_slice())?;
        VaultKeyRead::try_from((&blob, vault_id)).map(|key| Self(Some(key.0)))
    }
}

impl TryFrom<usize> for GeneratedVaultKey {
    type Error = String;

    fn try_from(len: usize) -> Result<Self, String> {
        let mut key = Zeroizing::new(vec![0_u8; len]);
        SystemRandom::new()
            .fill(&mut key)
            .map_err(|_| "failed to generate Vault encryption key".to_string())?;
        Ok(Self(key))
    }
}

impl TryFrom<(&VaultKeyContext, &str, &[u8])> for VaultKeyWritten {
    type Error = String;

    fn try_from((context, vault_id, key): (&VaultKeyContext, &str, &[u8])) -> Result<Self, String> {
        let mut store = WindowsCredentialStore::try_from((context.service.as_str(), vault_id))?;
        let blob = VaultKeyBlob::try_from((vault_id, key))?;
        let mut payload = Zeroizing::<Vec<u8>>::from(&blob);
        let created = Option::<Zeroizing<Vec<u8>>>::try_from(&store)?.is_none();
        let blob_len = u32::try_from(payload.len())
            .map_err(|_| "Vault credential blob exceeds u32 length".to_string())?;
        let credential = CredentialW {
            _flags: 0,
            _kind: CRED_TYPE_GENERIC,
            _target_name: store.target.0.as_mut_ptr(),
            _comment: ptr::null_mut(),
            _last_written: FileTime {
                _dw_low_date_time: 0,
                _dw_high_date_time: 0,
            },
            credential_blob_size: blob_len,
            credential_blob: payload.as_mut_ptr(),
            _persist: CRED_PERSIST_LOCAL_MACHINE,
            _attribute_count: 0,
            _attributes: ptr::null_mut(),
            _target_alias: ptr::null_mut(),
            _user_name: store.user.0.as_mut_ptr(),
        };
        let ok = unsafe { CredWriteW(&credential, 0) };
        if ok == 0 {
            return Err(format!(
                "failed to write Windows Credential Manager: {}",
                io::Error::last_os_error()
            ));
        }
        Ok(Self(KeyWriteReceipt { created }))
    }
}

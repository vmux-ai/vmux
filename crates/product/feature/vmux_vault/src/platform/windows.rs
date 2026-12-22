use core::ffi::c_void;
use std::fs::{Metadata, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::ptr;

use ring::rand::{SecureRandom, SystemRandom};
use vmux_path::WindowsHomeEnv;
use zeroize::Zeroizing;

use super::{VaultKeyPlatform, VaultPlatform, WindowsCloudRoots};
use crate::storage::keys::{KeyWriteReceipt, LOCKED, VaultCredentialTarget, VaultKeyBlob};

const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const CRED_TYPE_GENERIC: u32 = 1;
const CRED_PERSIST_LOCAL_MACHINE: u32 = 2;
const ERROR_NOT_FOUND: i32 = 1168;

#[repr(C)]
#[allow(dead_code)]
struct FileTime {
    dw_low_date_time: u32,
    dw_high_date_time: u32,
}

#[repr(C)]
#[allow(dead_code)]
struct CredentialW {
    flags: u32,
    kind: u32,
    target_name: *mut u16,
    comment: *mut u16,
    last_written: FileTime,
    credential_blob_size: u32,
    credential_blob: *mut u8,
    persist: u32,
    attribute_count: u32,
    attributes: *mut c_void,
    target_alias: *mut u16,
    user_name: *mut u16,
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

impl WideNullString {
    fn from_str(value: &str) -> Result<Self, String> {
        if value.contains('\0') {
            return Err("Windows credential string contains interior nul".to_string());
        }
        let mut units: Vec<u16> = value.encode_utf16().collect();
        units.push(0);
        Ok(Self(units))
    }

    fn as_ptr(&self) -> *const u16 {
        self.0.as_ptr()
    }

    fn as_mut_ptr(&mut self) -> *mut u16 {
        self.0.as_mut_ptr()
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

impl WindowsCredentialStore {
    fn for_vault(service: &str, vault_id: &str) -> Result<Self, String> {
        let target = VaultCredentialTarget::new(service, vault_id);
        let target_name = target.target_name()?;
        Ok(Self {
            target: WideNullString::from_str(&target_name)?,
            user: WideNullString::from_str(target.user_name())?,
        })
    }

    fn read_raw(&self) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
        let mut raw_ptr: *mut CredentialW = ptr::null_mut();
        let ok = unsafe { CredReadW(self.target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut raw_ptr) };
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
            std::slice::from_raw_parts(cred.credential_blob, cred.credential_blob_size as usize)
        };
        Ok(Some(Zeroizing::new(bytes.to_vec())))
    }

    fn write_raw(&mut self, blob: &[u8]) -> Result<(), String> {
        let blob_len = u32::try_from(blob.len())
            .map_err(|_| "Vault credential blob exceeds u32 length".to_string())?;
        let mut payload = Zeroizing::new(blob.to_vec());
        let credential = CredentialW {
            flags: 0,
            kind: CRED_TYPE_GENERIC,
            target_name: self.target.as_mut_ptr(),
            comment: ptr::null_mut(),
            last_written: FileTime {
                dw_low_date_time: 0,
                dw_high_date_time: 0,
            },
            credential_blob_size: blob_len,
            credential_blob: payload.as_mut_ptr(),
            persist: CRED_PERSIST_LOCAL_MACHINE,
            attribute_count: 0,
            attributes: ptr::null_mut(),
            target_alias: ptr::null_mut(),
            user_name: self.user.as_mut_ptr(),
        };
        let ok = unsafe { CredWriteW(&credential, 0) };
        if ok == 0 {
            return Err(format!(
                "failed to write Windows Credential Manager: {}",
                io::Error::last_os_error()
            ));
        }
        Ok(())
    }
}

pub(crate) struct Platform;

impl VaultPlatform for Platform {
    fn apply_regular_read_flags(options: &mut OpenOptions) {
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }

    fn create_private_dir(path: &Path) -> Result<(), String> {
        std::fs::create_dir(path).map_err(|error| error.to_string())
    }

    fn apply_private_file_mode(options: &mut OpenOptions) {
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }

    fn file_mode(metadata: &Metadata) -> u32 {
        if metadata.permissions().readonly() {
            0o444
        } else {
            0o644
        }
    }

    fn symlink_target(path: &Path) -> Result<Vec<u8>, String> {
        let target = std::fs::read_link(path).map_err(|error| error.to_string())?;
        let text = target
            .to_str()
            .ok_or_else(|| "Vault symlink target is not valid UTF-8".to_string())?;
        Ok(text.replace('\\', "/").into_bytes())
    }

    fn create_symlink(path: &Path, target: &[u8]) -> Result<(), String> {
        let target_str = std::str::from_utf8(target)
            .map_err(|_| "Vault symlink target is not valid UTF-8".to_string())?;
        let normalized = target_str.replace('/', r"\");
        let target_path = Path::new(&normalized);
        let is_dir = path
            .parent()
            .map(|parent| parent.join(target_path))
            .is_some_and(|resolved| resolved.is_dir());
        let result = if is_dir {
            std::os::windows::fs::symlink_dir(target_path, path)
        } else {
            std::os::windows::fs::symlink_file(target_path, path)
        };
        result.map_err(|error| error.to_string())
    }

    fn hostname() -> Option<String> {
        std::env::var("COMPUTERNAME")
            .or_else(|_| std::env::var("HOSTNAME"))
            .ok()
            .map(|device| device.trim().to_string())
            .filter(|device| !device.is_empty())
    }

    fn cloud_storage_roots(provider: &str) -> Vec<PathBuf> {
        let userprofile = std::env::var("USERPROFILE").ok();
        let homedrive = std::env::var("HOMEDRIVE").ok();
        let homepath = std::env::var("HOMEPATH").ok();
        let home = std::env::var("HOME").ok();
        let resolved_home = WindowsHomeEnv {
            userprofile: userprofile.as_deref(),
            homedrive: homedrive.as_deref(),
            homepath: homepath.as_deref(),
            home: home.as_deref(),
        }
        .resolve();
        let roots = WindowsCloudRoots {
            home: resolved_home,
            onedrive: std::env::var_os("OneDrive").map(PathBuf::from),
            onedrive_commercial: std::env::var_os("OneDriveCommercial").map(PathBuf::from),
            onedrive_consumer: std::env::var_os("OneDriveConsumer").map(PathBuf::from),
        };
        roots
            .candidates(provider)
            .into_iter()
            .filter(|root| root.is_dir())
            .collect()
    }
}

impl VaultKeyPlatform for Platform {
    type Context = WindowsKeyContext;

    fn create_key_context(_application_data: PathBuf) -> Self::Context {
        WindowsKeyContext {
            service: vmux_profile::Product::keychain_service().to_string(),
        }
    }

    fn read_key(context: &Self::Context, vault_id: &str) -> Result<Zeroizing<Vec<u8>>, String> {
        let store = WindowsCredentialStore::for_vault(&context.service, vault_id)?;
        let raw = store.read_raw()?.ok_or_else(|| LOCKED.to_string())?;
        VaultKeyBlob::try_from(raw.as_slice())?.key_for(vault_id)
    }

    fn observe_key(
        context: &Self::Context,
        vault_id: &str,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
        let store = WindowsCredentialStore::for_vault(&context.service, vault_id)?;
        let Some(raw) = store.read_raw()? else {
            return Ok(None);
        };
        VaultKeyBlob::try_from(raw.as_slice())?
            .key_for(vault_id)
            .map(Some)
    }

    fn generate_key(len: usize) -> Result<Zeroizing<Vec<u8>>, String> {
        let mut key = Zeroizing::new(vec![0_u8; len]);
        SystemRandom::new()
            .fill(&mut key)
            .map_err(|_| "failed to generate Vault encryption key".to_string())?;
        Ok(key)
    }

    fn write_key(
        context: &Self::Context,
        vault_id: &str,
        key: &[u8],
    ) -> Result<KeyWriteReceipt, String> {
        let mut store = WindowsCredentialStore::for_vault(&context.service, vault_id)?;
        let blob = VaultKeyBlob::new(vault_id, key)?;
        let encoded = Zeroizing::<Vec<u8>>::from(&blob);
        let created = store.read_raw()?.is_none();
        store.write_raw(&encoded)?;
        Ok(KeyWriteReceipt { created })
    }
}

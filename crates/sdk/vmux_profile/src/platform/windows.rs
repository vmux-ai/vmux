use core::ffi::c_void;
use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::ptr;
use std::time::{Duration, Instant};

use zeroize::{Zeroize, Zeroizing};

#[cfg(feature = "logging")]
use super::NofollowNonblockApplied;
use super::{
    AccountLock, BrowserProfileLinkCreated, CurrentRemoteApp, DataBase, ExistingAccountEnvelope,
    LockDowngradedToShared, NativeHome, RelocatedNoReplace, SafeStorageRootData,
    SafeStorageRootExistsSilently, SafeStorageRootWritten,
};
use crate::account_credentials::AccountCredentialsError;
use crate::safe_storage::{SafeStorageContext, SafeStorageError};
use crate::windows_layout::WindowsProfileLayout;
use crate::{Product, RemoteAppPaths};

const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
const ERROR_PRIVILEGE_NOT_HELD: i32 = 1314;
const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x0000_0001;
const DPAPI_ROOT_FILE: &str = "dpapi-root.bin";

#[repr(C)]
struct DataBlob {
    cb_data: u32,
    pb_data: *mut u8,
}

#[link(name = "crypt32")]
unsafe extern "system" {
    fn CryptProtectData(
        p_data_in: *const DataBlob,
        sz_data_descr: *const u16,
        p_optional_entropy: *const DataBlob,
        pv_reserved: *mut c_void,
        p_prompt_struct: *mut c_void,
        dw_flags: u32,
        p_data_out: *mut DataBlob,
    ) -> i32;

    fn CryptUnprotectData(
        p_data_in: *const DataBlob,
        ppsz_data_descr: *mut *mut u16,
        p_optional_entropy: *const DataBlob,
        pv_reserved: *mut c_void,
        p_prompt_struct: *mut c_void,
        dw_flags: u32,
        p_data_out: *mut DataBlob,
    ) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LocalFree(h_mem: *mut c_void) -> *mut c_void;

    fn MoveFileExW(
        lp_existing_file_name: *const u16,
        lp_new_file_name: *const u16,
        dw_flags: u32,
    ) -> i32;
}

struct WideNullString(Vec<u16>);

impl WideNullString {
    fn from_os_str(value: &OsStr) -> io::Result<Self> {
        let mut units: Vec<u16> = value.encode_wide().collect();
        if units.contains(&0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Windows path contains interior nul",
            ));
        }
        units.push(0);
        Ok(Self(units))
    }

    fn from_str(value: &str) -> Self {
        let mut units: Vec<u16> = value.encode_utf16().collect();
        units.push(0);
        Self(units)
    }

    fn as_ptr(&self) -> *const u16 {
        self.0.as_ptr()
    }
}

struct LocalBuffer {
    ptr: *mut u8,
    len: usize,
    zeroize_on_drop: bool,
}

impl Drop for LocalBuffer {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            if self.zeroize_on_drop && self.len > 0 {
                let slice = unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) };
                slice.zeroize();
            }
            unsafe {
                let _ = LocalFree(self.ptr.cast());
            }
        }
    }
}

struct DpapiEnvelope {
    entropy: Vec<u8>,
    description: WideNullString,
}

impl DpapiEnvelope {
    fn current() -> Self {
        Self {
            entropy: Product::keychain_service().as_bytes().to_vec(),
            description: WideNullString::from_str(Product::keychain_label()),
        }
    }

    fn protect(&self, plaintext: &[u8]) -> Result<Vec<u8>, SafeStorageError> {
        let cb_in = u32::try_from(plaintext.len())
            .map_err(|_| SafeStorageError::Crypto("DPAPI plaintext exceeds u32 length"))?;
        let cb_entropy = u32::try_from(self.entropy.len())
            .map_err(|_| SafeStorageError::Crypto("DPAPI entropy exceeds u32 length"))?;
        let input = DataBlob {
            cb_data: cb_in,
            pb_data: plaintext.as_ptr().cast_mut(),
        };
        let entropy = DataBlob {
            cb_data: cb_entropy,
            pb_data: self.entropy.as_ptr().cast_mut(),
        };
        let mut output = DataBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };
        let ok = unsafe {
            CryptProtectData(
                &input,
                self.description.as_ptr(),
                &entropy,
                ptr::null_mut(),
                ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            return Err(SafeStorageError::KeychainDenied(format!(
                "failed to protect Vmux Safe Storage root key via DPAPI: {}",
                io::Error::last_os_error()
            )));
        }
        let guard = LocalBuffer {
            ptr: output.pb_data,
            len: output.cb_data as usize,
            zeroize_on_drop: false,
        };
        if guard.ptr.is_null() || guard.len == 0 {
            return Err(SafeStorageError::Crypto("DPAPI returned empty ciphertext"));
        }
        let bytes = unsafe { std::slice::from_raw_parts(guard.ptr, guard.len) };
        Ok(bytes.to_vec())
    }

    fn unprotect(&self, ciphertext: &[u8]) -> Result<Zeroizing<Vec<u8>>, SafeStorageError> {
        let cb_in = u32::try_from(ciphertext.len()).map_err(|_| SafeStorageError::CorruptRoot)?;
        let cb_entropy = u32::try_from(self.entropy.len())
            .map_err(|_| SafeStorageError::Crypto("DPAPI entropy exceeds u32 length"))?;
        let input = DataBlob {
            cb_data: cb_in,
            pb_data: ciphertext.as_ptr().cast_mut(),
        };
        let entropy = DataBlob {
            cb_data: cb_entropy,
            pb_data: self.entropy.as_ptr().cast_mut(),
        };
        let mut output = DataBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };
        let ok = unsafe {
            CryptUnprotectData(
                &input,
                ptr::null_mut(),
                &entropy,
                ptr::null_mut(),
                ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            return Err(SafeStorageError::KeychainDenied(format!(
                "failed to unlock Vmux Safe Storage root key via DPAPI: {}",
                io::Error::last_os_error()
            )));
        }
        let guard = LocalBuffer {
            ptr: output.pb_data,
            len: output.cb_data as usize,
            zeroize_on_drop: true,
        };
        if guard.ptr.is_null() || guard.len == 0 {
            return Err(SafeStorageError::CorruptRoot);
        }
        let bytes = unsafe { std::slice::from_raw_parts(guard.ptr, guard.len) };
        Ok(Zeroizing::new(bytes.to_vec()))
    }
}

impl From<()> for NativeHome {
    fn from((): ()) -> Self {
        Self(vmux_path::UserHome::current().map_or_else(|| PathBuf::from(r"C:\"), PathBuf::from))
    }
}

impl From<PathBuf> for DataBase {
    fn from(home: PathBuf) -> Self {
        let local = std::env::var("LOCALAPPDATA").ok();
        Self(WindowsProfileLayout::data_base_for(local.as_deref(), &home))
    }
}

impl TryFrom<CurrentRemoteApp> for RemoteAppPaths {
    type Error = ();

    fn try_from(CurrentRemoteApp: CurrentRemoteApp) -> Result<Self, Self::Error> {
        let base = DataBase::from(NativeHome::from(()).0).0;
        Ok(Self::at(base.join(Product::remote_data_name())))
    }
}

#[cfg(feature = "logging")]
impl From<&mut OpenOptions> for NofollowNonblockApplied {
    fn from(options: &mut OpenOptions) -> Self {
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        Self(())
    }
}

impl TryFrom<(&Path, &Path)> for BrowserProfileLinkCreated {
    type Error = io::Error;

    fn try_from((source, destination): (&Path, &Path)) -> io::Result<Self> {
        let Some(name) = source.file_name() else {
            return Ok(Self(()));
        };
        match std::os::windows::fs::symlink_dir(name, destination) {
            Ok(()) => Ok(Self(())),
            Err(error) if error.raw_os_error() == Some(ERROR_PRIVILEGE_NOT_HELD) => Ok(Self(())),
            Err(error) => Err(error),
        }
    }
}

impl TryFrom<&File> for LockDowngradedToShared {
    type Error = io::Error;

    fn try_from(file: &File) -> io::Result<Self> {
        file.unlock()?;
        Ok(Self(false))
    }
}

impl TryFrom<(&Path, &Path)> for RelocatedNoReplace {
    type Error = io::Error;

    fn try_from((source, target): (&Path, &Path)) -> io::Result<Self> {
        let src = WideNullString::from_os_str(source.as_os_str())?;
        let dst = WideNullString::from_os_str(target.as_os_str())?;
        let status = unsafe { MoveFileExW(src.as_ptr(), dst.as_ptr(), 0) };
        if status != 0 {
            Ok(Self(()))
        } else {
            Err(io::Error::last_os_error())
        }
    }
}

impl TryFrom<(&Path, &Path)> for ExistingAccountEnvelope {
    type Error = AccountCredentialsError;

    fn try_from((context_dir, file_path): (&Path, &Path)) -> Result<Self, Self::Error> {
        let parent = file_path
            .parent()
            .ok_or(AccountCredentialsError::InvalidPath)?;
        for directory in [context_dir, parent] {
            match directory.symlink_metadata() {
                Ok(metadata)
                    if metadata.is_dir()
                        && (metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0) => {}
                Ok(_) => return Err(AccountCredentialsError::SymlinkDirectory),
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self(None)),
                Err(error) => return Err(AccountCredentialsError::Io(error.to_string())),
            }
        }
        let held = match OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(file_path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self(None)),
            Err(error) => return Err(AccountCredentialsError::Io(error.to_string())),
        };
        let metadata = held
            .metadata()
            .map_err(|error| AccountCredentialsError::Io(error.to_string()))?;
        if !metadata.is_file()
            || (metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
            || metadata.len() > 4096
        {
            return Err(AccountCredentialsError::InvalidEnvelopeFile);
        }
        let mut envelope = Vec::new();
        held.take(4097)
            .read_to_end(&mut envelope)
            .map_err(|error| AccountCredentialsError::Io(error.to_string()))?;
        if envelope.len() > 4096 {
            return Err(AccountCredentialsError::InvalidEnvelopeFile);
        }
        Ok(Self(Some(envelope)))
    }
}

impl TryFrom<(&Path, &Path)> for AccountLock {
    type Error = AccountCredentialsError;

    fn try_from((context_dir, lock_path): (&Path, &Path)) -> Result<Self, Self::Error> {
        let parent = lock_path
            .parent()
            .ok_or(AccountCredentialsError::InvalidPath)?;
        for path in [context_dir, parent] {
            if let Ok(metadata) = path.symlink_metadata()
                && (!metadata.is_dir()
                    || (metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0))
            {
                return Err(AccountCredentialsError::SymlinkDirectory);
            }
        }
        std::fs::create_dir_all(parent)
            .map_err(|error| AccountCredentialsError::Io(error.to_string()))?;
        let held = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(lock_path)
            .map_err(|error| AccountCredentialsError::Io(error.to_string()))?;
        let metadata = held
            .metadata()
            .map_err(|error| AccountCredentialsError::Io(error.to_string()))?;
        if !metadata.is_file() || (metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0) {
            return Err(AccountCredentialsError::InvalidLockFile);
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match held.try_lock() {
                Ok(()) => break,
                Err(std::fs::TryLockError::Error(error))
                    if error.kind() == io::ErrorKind::Interrupted =>
                {
                    continue;
                }
                Err(std::fs::TryLockError::WouldBlock) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => return Err(AccountCredentialsError::Io(error.to_string())),
            }
        }
        Ok(Self(held))
    }
}

impl TryFrom<(&SafeStorageContext, bool)> for SafeStorageRootData {
    type Error = SafeStorageError;

    fn try_from((context, _silent): (&SafeStorageContext, bool)) -> Result<Self, Self::Error> {
        context.require_desktop_process()?;
        let Some(ciphertext) = context.protected_file(DPAPI_ROOT_FILE).read()? else {
            return Ok(Self(None));
        };
        DpapiEnvelope::current()
            .unprotect(&ciphertext)
            .map(Some)
            .map(Self)
    }
}

impl TryFrom<(&SafeStorageContext, &[u8])> for SafeStorageRootWritten {
    type Error = SafeStorageError;

    fn try_from((context, payload): (&SafeStorageContext, &[u8])) -> Result<Self, Self::Error> {
        context.require_desktop_process()?;
        let ciphertext = DpapiEnvelope::current().protect(payload)?;
        context.protected_file(DPAPI_ROOT_FILE).write(&ciphertext)?;
        Ok(Self(()))
    }
}

impl From<()> for SafeStorageRootExistsSilently {
    fn from((): ()) -> Self {
        Self(false)
    }
}

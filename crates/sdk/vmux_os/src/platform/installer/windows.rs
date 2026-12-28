use core::ffi::c_void;
use std::ffi::OsStr;
use std::fs::{self, File, Metadata, OpenOptions};
#[cfg(not(feature = "installer-jobs"))]
use std::io;
#[cfg(feature = "installer-jobs")]
use std::io::{self, Read};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{self as win_fs, MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::Path;

use super::win32_spec::{
    ATOMIC_REPLACE_FLAGS, ByHandleFileInformation, ERROR_PRIVILEGE_NOT_HELD,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, Win32ClearReadonly,
    Win32FileIdentity, Win32SameFile,
};
use super::{
    ArchiveModeSet, ArchiveSymlinkCreated, BinLinkStaged, RegularNonReparse,
    RegularReadFlagsApplied, SameFileVerified, StagedBinReplaced,
};
#[cfg(feature = "installer-jobs")]
use super::{CopiedBinMatched, ExecutableMarked};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetFileInformationByHandle(
        h_file: *mut c_void,
        lp_file_information: *mut ByHandleFileInformation,
    ) -> i32;

    fn MoveFileExW(
        lp_existing_file_name: *const u16,
        lp_new_file_name: *const u16,
        dw_flags: u32,
    ) -> i32;
}

struct WideNullString(Vec<u16>);

impl TryFrom<&OsStr> for WideNullString {
    type Error = io::Error;

    fn try_from(value: &OsStr) -> io::Result<Self> {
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
}

#[derive(Clone, Copy)]
struct FileHandleIdentity<'a>(&'a File);

impl TryFrom<FileHandleIdentity<'_>> for Win32FileIdentity {
    type Error = io::Error;

    fn try_from(file: FileHandleIdentity<'_>) -> io::Result<Self> {
        let mut info = ByHandleFileInformation::default();
        let ok = unsafe { GetFileInformationByHandle(file.0.as_raw_handle().cast(), &mut info) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self::from(&info))
    }
}

impl From<&mut OpenOptions> for RegularReadFlagsApplied {
    fn from(options: &mut OpenOptions) -> Self {
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        Self(())
    }
}

impl From<&Metadata> for RegularNonReparse {
    fn from(metadata: &Metadata) -> Self {
        let kind = metadata.file_type();
        Self(
            kind.is_file()
                && !kind.is_symlink()
                && (metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0),
        )
    }
}

impl TryFrom<(&Path, &Path)> for ArchiveSymlinkCreated {
    type Error = String;

    fn try_from((target, link): (&Path, &Path)) -> Result<Self, Self::Error> {
        let resolved = match link.parent() {
            Some(parent) => parent.join(target),
            None => target.to_path_buf(),
        };
        let is_dir = fs::symlink_metadata(&resolved).is_ok_and(|meta| meta.is_dir());
        let outcome = if is_dir {
            win_fs::symlink_dir(target, link)
        } else {
            win_fs::symlink_file(target, link)
        };
        match outcome {
            Ok(()) => Ok(Self(())),
            Err(error) if !is_dir && error.raw_os_error() == Some(ERROR_PRIVILEGE_NOT_HELD) => {
                let meta =
                    fs::symlink_metadata(&resolved).map_err(|copy_err| copy_err.to_string())?;
                if !RegularNonReparse::from(&meta).0 {
                    return Err(error.to_string());
                }
                fs::copy(&resolved, link)
                    .map(|_| Self(()))
                    .map_err(|copy_err| copy_err.to_string())
            }
            Err(error) => Err(error.to_string()),
        }
    }
}

impl TryFrom<(&Path, u32)> for ArchiveModeSet {
    type Error = String;

    fn try_from((path, mode): (&Path, u32)) -> Result<Self, Self::Error> {
        let metadata = fs::symlink_metadata(path).map_err(|error| error.to_string())?;
        if !RegularNonReparse::from(&metadata).0 {
            return Err("archive output must be a regular non-reparse file".to_string());
        }
        if Win32ClearReadonly::from(mode).0 {
            let mut permissions = metadata.permissions();
            if permissions.readonly() {
                permissions.set_readonly(false);
                fs::set_permissions(path, permissions).map_err(|error| error.to_string())?;
            }
        }
        Ok(Self(()))
    }
}

impl TryFrom<(&File, &File)> for SameFileVerified {
    type Error = String;

    fn try_from((first, second): (&File, &File)) -> Result<Self, Self::Error> {
        let first_id = Win32FileIdentity::try_from(FileHandleIdentity(first))
            .map_err(|error| error.to_string())?;
        let second_id = Win32FileIdentity::try_from(FileHandleIdentity(second))
            .map_err(|error| error.to_string())?;
        if !Win32SameFile::from((first_id, second_id)).0 {
            return Err("archive file changed during extraction".to_string());
        }
        Ok(Self(()))
    }
}

#[cfg(feature = "installer-jobs")]
impl TryFrom<(&Path, &Metadata)> for ExecutableMarked {
    type Error = String;

    fn try_from((path, metadata): (&Path, &Metadata)) -> Result<Self, Self::Error> {
        if !RegularNonReparse::from(metadata).0 {
            return Err("package executable must be a regular non-reparse file".to_string());
        }
        let mut permissions = metadata.permissions();
        if permissions.readonly() {
            permissions.set_readonly(false);
            fs::set_permissions(path, permissions).map_err(|error| error.to_string())?;
        }
        Ok(Self(()))
    }
}

impl TryFrom<(&Path, &Path)> for BinLinkStaged {
    type Error = io::Error;

    fn try_from((target, temporary): (&Path, &Path)) -> io::Result<Self> {
        let metadata = fs::symlink_metadata(target)?;
        if !RegularNonReparse::from(&metadata).0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "package binary must be a regular non-reparse file",
            ));
        }
        if fs::hard_link(target, temporary).is_ok() {
            return Ok(Self(()));
        }
        fs::copy(target, temporary)?;
        Ok(Self(()))
    }
}

impl TryFrom<(&Path, &Path)> for StagedBinReplaced {
    type Error = io::Error;

    fn try_from((temporary, link): (&Path, &Path)) -> io::Result<Self> {
        let source = WideNullString::try_from(temporary.as_os_str())?;
        let destination = WideNullString::try_from(link.as_os_str())?;
        let ok = unsafe {
            MoveFileExW(
                source.0.as_ptr(),
                destination.0.as_ptr(),
                ATOMIC_REPLACE_FLAGS,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(()))
    }
}

#[cfg(feature = "installer-jobs")]
impl From<(&Path, &Path, &Metadata)> for CopiedBinMatched {
    fn from((path, expected, metadata): (&Path, &Path, &Metadata)) -> Self {
        if !RegularNonReparse::from(metadata).0 {
            return Self(false);
        }
        let Ok(exp) = fs::symlink_metadata(expected) else {
            return Self(false);
        };
        if !RegularNonReparse::from(&exp).0 || exp.len() != metadata.len() {
            return Self(false);
        }
        let mut a_opts = OpenOptions::new();
        a_opts.read(true);
        let _ = RegularReadFlagsApplied::from(&mut a_opts);
        let Ok(mut a) = a_opts.open(path) else {
            return Self(false);
        };
        let mut b_opts = OpenOptions::new();
        b_opts.read(true);
        let _ = RegularReadFlagsApplied::from(&mut b_opts);
        let Ok(mut b) = b_opts.open(expected) else {
            return Self(false);
        };
        if let (Ok(id_a), Ok(id_b)) = (
            Win32FileIdentity::try_from(FileHandleIdentity(&a)),
            Win32FileIdentity::try_from(FileHandleIdentity(&b)),
        ) && Win32SameFile::from((id_a, id_b)).0
        {
            return Self(true);
        }
        let (mut buf_a, mut buf_b) = ([0u8; 8192], [0u8; 8192]);
        loop {
            let Ok(n) = a.read(&mut buf_a) else {
                return Self(false);
            };
            let Ok(m) = b.read(&mut buf_b) else {
                return Self(false);
            };
            if n != m || buf_a[..n] != buf_b[..m] {
                return Self(false);
            }
            if n == 0 {
                return Self(true);
            }
        }
    }
}

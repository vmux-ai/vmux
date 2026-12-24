use core::ffi::c_void;
use std::ffi::{OsStr, OsString};
use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::ToolPlatform;
use crate::platform::win32_spec::{
    ByHandleFileInformation, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_NAME_NORMALIZED, FILE_SHARE_ALL, Win32DirectoryFlags,
    Win32HandleIdentity, Win32PathExtList, Win32PathHelper, Win32ToolInvocation,
};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetFileInformationByHandle(
        h_file: *mut c_void,
        lp_file_information: *mut ByHandleFileInformation,
    ) -> i32;

    fn GetFinalPathNameByHandleW(
        h_file: *mut c_void,
        lpsz_file_path: *mut u16,
        cch_file_path: u32,
        dw_flags: u32,
    ) -> u32;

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
                ErrorKind::InvalidInput,
                "Windows path contains interior nul",
            ));
        }
        units.push(0);
        Ok(Self(units))
    }
}

struct FileHandleIdentity<'a>(&'a File);

impl TryFrom<FileHandleIdentity<'_>> for Win32HandleIdentity {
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

pub(crate) struct Host;

impl ToolPlatform for Host {
    fn apply_nonblock(options: &mut OpenOptions) {
        options.share_mode(FILE_SHARE_ALL);
    }

    fn apply_nofollow_nonblock(options: &mut OpenOptions) {
        options
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .share_mode(FILE_SHARE_ALL);
    }

    fn file_device_and_inode(metadata: &Metadata) -> Result<(u64, u64), String> {
        Ok((
            u64::from(metadata.file_attributes()),
            metadata.creation_time(),
        ))
    }

    fn move_exclusive(source: &Path, target: &Path) -> Result<(), String> {
        let source =
            WideNullString::try_from(source.as_os_str()).map_err(|error| error.to_string())?;
        let target =
            WideNullString::try_from(target.as_os_str()).map_err(|error| error.to_string())?;
        let ok = unsafe { MoveFileExW(source.0.as_ptr(), target.0.as_ptr(), 0) };
        if ok == 0 {
            return Err(io::Error::last_os_error().to_string());
        }
        Ok(())
    }

    fn open_directory(path: &Path) -> io::Result<File> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .share_mode(FILE_SHARE_ALL)
            .open(path)?;
        if !file.metadata()?.is_dir() {
            return Err(io::Error::new(
                ErrorKind::NotADirectory,
                "path is not a directory",
            ));
        }
        Ok(file)
    }

    fn open_child_directory(dir: &File, name: &OsStr, scoped: bool) -> io::Result<File> {
        Win32PathHelper::validate_entry_name(name)?;
        let flags = Win32DirectoryFlags { scoped };
        let child_path = Self::directory_location(dir)?.join(name);
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(flags.open_flags())
            .share_mode(FILE_SHARE_ALL)
            .open(&child_path)?;
        let metadata = file.metadata()?;
        if !flags.accepts_attributes(metadata.file_attributes()) {
            return Err(io::Error::new(
                ErrorKind::NotADirectory,
                "child entry is not an accepted directory",
            ));
        }
        Ok(file)
    }

    fn open_entry(dir: &File, name: &OsStr) -> io::Result<File> {
        Win32PathHelper::validate_entry_name(name)?;
        let entry_path = Self::directory_location(dir)?.join(name);
        OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .share_mode(FILE_SHARE_ALL)
            .open(entry_path)
    }

    fn create_private_subdir(dir: &File, name: &OsStr) -> io::Result<()> {
        Win32PathHelper::validate_entry_name(name)?;
        let path = Self::directory_location(dir)?.join(name);
        std::fs::create_dir(path)
    }

    fn rename_exclusive_at(
        dir: &File,
        name: &OsStr,
        target: &File,
        destination: &OsStr,
    ) -> io::Result<()> {
        Win32PathHelper::validate_entry_name(name)?;
        Win32PathHelper::validate_entry_name(destination)?;
        let source_path = Self::directory_location(dir)?.join(name);
        let target_path = Self::directory_location(target)?.join(destination);
        let source = WideNullString::try_from(source_path.as_os_str())?;
        let target = WideNullString::try_from(target_path.as_os_str())?;
        let ok = unsafe { MoveFileExW(source.0.as_ptr(), target.0.as_ptr(), 0) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn unlink_at(dir: &File, name: &OsStr, directory: bool) -> io::Result<()> {
        Win32PathHelper::validate_entry_name(name)?;
        let path = Self::directory_location(dir)?.join(name);
        if directory {
            std::fs::remove_dir(path)
        } else {
            let meta = std::fs::symlink_metadata(&path)?;
            if meta.is_dir() {
                std::fs::remove_dir(path)
            } else {
                std::fs::remove_file(path)
            }
        }
    }

    fn read_link_at(dir: &File, name: &OsStr) -> io::Result<PathBuf> {
        Win32PathHelper::validate_entry_name(name)?;
        let path = Self::directory_location(dir)?.join(name);
        let metadata = std::fs::symlink_metadata(&path)?;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "entry is not a symbolic link",
            ));
        }
        std::fs::read_link(path)
    }

    fn directory_location(dir: &File) -> io::Result<PathBuf> {
        let mut buffer = vec![0u16; 260];
        loop {
            let written = unsafe {
                GetFinalPathNameByHandleW(
                    dir.as_raw_handle().cast(),
                    buffer.as_mut_ptr(),
                    buffer.len() as u32,
                    FILE_NAME_NORMALIZED,
                )
            };
            if written == 0 {
                return Err(io::Error::last_os_error());
            }
            let needed = written as usize;
            if needed < buffer.len() {
                buffer.truncate(needed);
                let text = OsString::from_wide(&buffer).to_string_lossy().into_owned();
                return Ok(Win32PathHelper::new(&text).strip_extended_prefix());
            }
            if needed > 32_768 {
                return Err(io::Error::other("native directory path exceeds limit"));
            }
            buffer.resize(needed + 1, 0);
        }
    }

    fn same_file(left: &File, right: &File) -> io::Result<bool> {
        let left_id = Win32HandleIdentity::try_from(FileHandleIdentity(left))?;
        let right_id = Win32HandleIdentity::try_from(FileHandleIdentity(right))?;
        Ok(left_id == right_id)
    }

    fn symlink_at(dir: &File, source: &Path, name: &OsStr) -> io::Result<()> {
        Win32PathHelper::validate_entry_name(name)?;
        let parent = Self::directory_location(dir)?;
        let link_path = parent.join(name);
        let resolved = if source.is_absolute() {
            source.to_path_buf()
        } else {
            parent.join(source)
        };
        if std::fs::metadata(&resolved).is_ok_and(|meta| meta.is_dir()) {
            std::os::windows::fs::symlink_dir(source, link_path)
        } else {
            std::os::windows::fs::symlink_file(source, link_path)
        }
    }

    fn resolve_executable(program: &str) -> Option<PathBuf> {
        let pathext = Win32PathExtList::from_env_value(std::env::var("PATHEXT").ok().as_deref());
        if program.contains(['/', '\\']) {
            return pathext
                .explicit_candidates(program)
                .into_iter()
                .find(|candidate| candidate.is_file());
        }
        for directory in vmux_path::Executable::search_paths() {
            for candidate in pathext.candidates(&directory, program) {
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
        None
    }

    fn prepare_command(program: &Path, arguments: &[String]) -> Command {
        let plan = Win32ToolInvocation::plan(program, arguments);
        let mut command = Command::new(&plan.program);
        command.args(&plan.args);
        if let Some(raw_cmd_line) = &plan.raw_cmd_line {
            command.raw_arg(raw_cmd_line);
        }
        command.creation_flags(plan.creation_flags);
        command
    }
}

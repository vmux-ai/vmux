use core::ffi::c_void;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt, symlink_dir, symlink_file};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use vmux_path::EnvText;

use super::{
    DeviceInode, DirectoryLocation, ExclusiveMove, ExclusiveRenameAt, LinkTargetAt,
    NofollowNonblockApplied, NonblockApplied, OpenedChildDirectory, OpenedDirectory, OpenedEntry,
    PreparedCommand, PrivateSubdirCreated, ResolvedExecutable, SameFile, SymlinkedAt, UnlinkedAt,
};
use crate::platform::win32_spec::{
    ByHandleFileInformation, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_NAME_NORMALIZED, FILE_SHARE_ALL, Win32DirectoryFlags,
    Win32HandleIdentity, Win32PathCandidates, Win32PathExtList, Win32PathHelper,
    Win32ToolInvocation,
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

impl From<&mut OpenOptions> for NonblockApplied {
    fn from(options: &mut OpenOptions) -> Self {
        options.share_mode(FILE_SHARE_ALL);
        Self(())
    }
}

impl From<&mut OpenOptions> for NofollowNonblockApplied {
    fn from(options: &mut OpenOptions) -> Self {
        options
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .share_mode(FILE_SHARE_ALL);
        Self(())
    }
}

impl TryFrom<&Metadata> for DeviceInode {
    type Error = String;

    fn try_from(metadata: &Metadata) -> Result<Self, Self::Error> {
        Ok(Self((
            u64::from(metadata.file_attributes()),
            metadata.creation_time(),
        )))
    }
}

impl TryFrom<(&Path, &Path)> for ExclusiveMove {
    type Error = String;

    fn try_from((source, target): (&Path, &Path)) -> Result<Self, Self::Error> {
        let source =
            WideNullString::try_from(source.as_os_str()).map_err(|error| error.to_string())?;
        let target =
            WideNullString::try_from(target.as_os_str()).map_err(|error| error.to_string())?;
        let ok = unsafe { MoveFileExW(source.0.as_ptr(), target.0.as_ptr(), 0) };
        if ok == 0 {
            return Err(io::Error::last_os_error().to_string());
        }
        Ok(Self(()))
    }
}

impl TryFrom<&Path> for OpenedDirectory {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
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
        Ok(Self(file))
    }
}

impl TryFrom<(&File, &OsStr, bool)> for OpenedChildDirectory {
    type Error = io::Error;

    fn try_from((dir, name, scoped): (&File, &OsStr, bool)) -> io::Result<Self> {
        <()>::try_from(Win32PathHelper(name))?;
        let flags = Win32DirectoryFlags { scoped };
        let child_path = DirectoryLocation::try_from(dir)?.0.join(name);
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(u32::from(flags))
            .share_mode(FILE_SHARE_ALL)
            .open(&child_path)?;
        let metadata = file.metadata()?;
        if Win32DirectoryFlags::try_from((flags, metadata.file_attributes())).is_err() {
            return Err(io::Error::new(
                ErrorKind::NotADirectory,
                "child entry is not an accepted directory",
            ));
        }
        Ok(Self(file))
    }
}

impl TryFrom<(&File, &OsStr)> for OpenedEntry {
    type Error = io::Error;

    fn try_from((dir, name): (&File, &OsStr)) -> io::Result<Self> {
        <()>::try_from(Win32PathHelper(name))?;
        let entry_path = DirectoryLocation::try_from(dir)?.0.join(name);
        OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .share_mode(FILE_SHARE_ALL)
            .open(entry_path)
            .map(Self)
    }
}

impl TryFrom<(&File, &OsStr)> for PrivateSubdirCreated {
    type Error = io::Error;

    fn try_from((dir, name): (&File, &OsStr)) -> io::Result<Self> {
        <()>::try_from(Win32PathHelper(name))?;
        let path = DirectoryLocation::try_from(dir)?.0.join(name);
        fs::create_dir(path)?;
        Ok(Self(()))
    }
}

impl TryFrom<(&File, &OsStr, &File, &OsStr)> for ExclusiveRenameAt {
    type Error = io::Error;

    fn try_from(
        (dir, name, target, destination): (&File, &OsStr, &File, &OsStr),
    ) -> io::Result<Self> {
        <()>::try_from(Win32PathHelper(name))?;
        <()>::try_from(Win32PathHelper(destination))?;
        let source_path = DirectoryLocation::try_from(dir)?.0.join(name);
        let target_path = DirectoryLocation::try_from(target)?.0.join(destination);
        let source = WideNullString::try_from(source_path.as_os_str())?;
        let target = WideNullString::try_from(target_path.as_os_str())?;
        let ok = unsafe { MoveFileExW(source.0.as_ptr(), target.0.as_ptr(), 0) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(()))
    }
}

impl TryFrom<(&File, &OsStr, bool)> for UnlinkedAt {
    type Error = io::Error;

    fn try_from((dir, name, directory): (&File, &OsStr, bool)) -> io::Result<Self> {
        <()>::try_from(Win32PathHelper(name))?;
        let path = DirectoryLocation::try_from(dir)?.0.join(name);
        if directory {
            fs::remove_dir(path)?;
        } else {
            let meta = fs::symlink_metadata(&path)?;
            if meta.is_dir() {
                fs::remove_dir(path)?;
            } else {
                fs::remove_file(path)?;
            }
        }
        Ok(Self(()))
    }
}

impl TryFrom<(&File, &OsStr)> for LinkTargetAt {
    type Error = io::Error;

    fn try_from((dir, name): (&File, &OsStr)) -> io::Result<Self> {
        <()>::try_from(Win32PathHelper(name))?;
        let path = DirectoryLocation::try_from(dir)?.0.join(name);
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "entry is not a symbolic link",
            ));
        }
        fs::read_link(path).map(Self)
    }
}

impl TryFrom<&File> for DirectoryLocation {
    type Error = io::Error;

    fn try_from(dir: &File) -> io::Result<Self> {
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
                let text = OsString::from_wide(&buffer);
                return Ok(Self(PathBuf::from(Win32PathHelper(text.as_os_str()))));
            }
            if needed > 32_768 {
                return Err(io::Error::other("native directory path exceeds limit"));
            }
            buffer.resize(needed + 1, 0);
        }
    }
}

impl TryFrom<(&File, &File)> for SameFile {
    type Error = io::Error;

    fn try_from((left, right): (&File, &File)) -> io::Result<Self> {
        let left_id = Win32HandleIdentity::try_from(FileHandleIdentity(left))?;
        let right_id = Win32HandleIdentity::try_from(FileHandleIdentity(right))?;
        Ok(Self(left_id == right_id))
    }
}

impl TryFrom<(&File, &Path, &OsStr)> for SymlinkedAt {
    type Error = io::Error;

    fn try_from((dir, source, name): (&File, &Path, &OsStr)) -> io::Result<Self> {
        <()>::try_from(Win32PathHelper(name))?;
        let parent = DirectoryLocation::try_from(dir)?.0;
        let link_path = parent.join(name);
        let resolved = if source.is_absolute() {
            source.to_path_buf()
        } else {
            parent.join(source)
        };
        if fs::metadata(&resolved).is_ok_and(|meta| meta.is_dir()) {
            symlink_dir(source, link_path)?;
        } else {
            symlink_file(source, link_path)?;
        }
        Ok(Self(()))
    }
}

impl From<&str> for ResolvedExecutable {
    fn from(program: &str) -> Self {
        let pathext = Win32PathExtList::from(EnvText::from("PATHEXT").0.as_deref());
        if program.contains(['/', '\\']) {
            return Self(
                Win32PathCandidates::from((&pathext, program))
                    .0
                    .into_iter()
                    .find(|candidate| candidate.is_file()),
            );
        }
        for directory in Vec::<PathBuf>::from(vmux_path::ExecutableSearchPaths) {
            for candidate in Win32PathCandidates::from((&pathext, directory.as_path(), program)).0 {
                if candidate.is_file() {
                    return Self(Some(candidate));
                }
            }
        }
        Self(None)
    }
}

impl From<(&Path, &[String])> for PreparedCommand {
    fn from((program, arguments): (&Path, &[String])) -> Self {
        let plan = Win32ToolInvocation::from((program, arguments));
        let mut command = Command::new(&plan.program);
        command.args(&plan.args);
        if let Some(raw_cmd_line) = &plan.raw_cmd_line {
            command.raw_arg(raw_cmd_line);
        }
        command.creation_flags(plan.creation_flags);
        Self(command)
    }
}

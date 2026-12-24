use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use crate::platform::PathPlatform;
use crate::windows_path::{WindowsHomeEnv, WindowsPathExt, WindowsPathValidator};

const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0000_0010;

struct WindowsEnvVar(&'static str);

impl WindowsEnvVar {
    fn read(self) -> Option<String> {
        std::env::var(self.0).ok()
    }
}

pub(crate) struct Host;

impl PathPlatform for Host {
    fn set_permissions_mode(_path: &Path, _mode: u32) -> io::Result<()> {
        Ok(())
    }

    fn set_file_permissions_mode(_file: &File, _mode: u32) -> io::Result<()> {
        Ok(())
    }

    fn create_dir_all_with_mode(path: &Path, _mode: u32) -> io::Result<()> {
        std::fs::create_dir_all(path)
    }

    fn apply_create_mode(_options: &mut OpenOptions, _mode: u32) {}

    fn sync_parent_dir(_parent: &Path) -> io::Result<()> {
        Ok(())
    }

    fn apply_regular_open_flags(options: &mut OpenOptions, follow_symlinks: bool) {
        if !follow_symlinks {
            options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        }
    }

    fn is_executable(path: &Path) -> bool {
        let Ok(metadata) = std::fs::metadata(path) else {
            return false;
        };
        if metadata.file_attributes() & FILE_ATTRIBUTE_DIRECTORY != 0 {
            return false;
        }
        let pathext = WindowsEnvVar("PATHEXT").read();
        WindowsPathExt::new(pathext.as_deref()).matches_path(path)
    }

    fn executable_candidates(directory: &Path, command: &str) -> Vec<PathBuf> {
        let pathext = WindowsEnvVar("PATHEXT").read();
        WindowsPathExt::new(pathext.as_deref()).candidates(directory, command)
    }

    fn home_dir() -> Option<PathBuf> {
        let userprofile = WindowsEnvVar("USERPROFILE").read();
        let homedrive = WindowsEnvVar("HOMEDRIVE").read();
        let homepath = WindowsEnvVar("HOMEPATH").read();
        let home = WindowsEnvVar("HOME").read();
        WindowsHomeEnv {
            userprofile: userprofile.as_deref(),
            homedrive: homedrive.as_deref(),
            homepath: homepath.as_deref(),
            home: home.as_deref(),
        }
        .resolve()
    }

    fn fallback_executable_dirs() -> &'static [&'static str] {
        &[]
    }

    fn file_url_to_path(decoded: &str) -> Option<PathBuf> {
        let raw = WindowsPathValidator::from_file_url_path(decoded)?;
        let path = PathBuf::from(raw);
        path.is_absolute().then_some(path)
    }
}

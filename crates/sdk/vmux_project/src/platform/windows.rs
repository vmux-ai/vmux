use std::fs::OpenOptions;
use std::io::{self, Read};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::ProjectPlatform;
use crate::Error;
use crate::windows_path::{
    CREATE_NO_WINDOW, ERROR_PRIVILEGE_NOT_HELD, FILE_FLAG_OPEN_REPARSE_POINT, WindowsJunctionArgs,
    WindowsNormalizedPath, WindowsReparseAttributes, WindowsReparseStatus, WindowsRootMatch,
    WindowsRootStrip,
};

pub(crate) struct Host;

impl ProjectPlatform for Host {
    fn is_symlink(path: &Path) -> bool {
        std::fs::symlink_metadata(path).is_ok_and(|metadata| {
            let status = WindowsReparseStatus::from(WindowsReparseAttributes {
                file_attributes: metadata.file_attributes(),
                reparse_tag: None,
            });
            metadata.file_type().is_symlink() || status.is_reparse_point
        })
    }

    fn read_to_string(path: &Path) -> io::Result<String> {
        let meta = std::fs::symlink_metadata(path)?;
        let meta_status = WindowsReparseStatus::from(WindowsReparseAttributes {
            file_attributes: meta.file_attributes(),
            reparse_tag: None,
        });
        if meta.file_type().is_symlink()
            || meta_status.is_reparse_point
            || !meta.file_type().is_file()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "project store path must be a regular file",
            ));
        }
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        let opened = file.metadata()?;
        let opened_status = WindowsReparseStatus::from(WindowsReparseAttributes {
            file_attributes: opened.file_attributes(),
            reparse_tag: None,
        });
        if opened.file_type().is_symlink()
            || opened_status.is_reparse_point
            || !opened.file_type().is_file()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "project store path must be a regular file",
            ));
        }
        if opened.len() > Self::MAX_STORE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "project store file exceeds maximum size",
            ));
        }
        let mut bytes = Vec::new();
        file.by_ref()
            .take(Self::MAX_STORE_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > Self::MAX_STORE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "project store file exceeds maximum size",
            ));
        }
        String::from_utf8(bytes).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    fn symlink_dir(original: &Path, link: &Path) -> Result<(), Error> {
        let original_text = original.to_string_lossy();
        let link_text = link.to_string_lossy();
        let normalized_original =
            WindowsNormalizedPath::try_from(original_text.as_ref()).map_err(Error::Unavailable)?;
        let normalized_link =
            WindowsNormalizedPath::try_from(link_text.as_ref()).map_err(Error::Unavailable)?;
        match std::os::windows::fs::symlink_dir(
            &normalized_original.display,
            &normalized_link.display,
        ) {
            Ok(()) => Ok(()),
            Err(error)
                if error.kind() == io::ErrorKind::PermissionDenied
                    || error.raw_os_error() == Some(ERROR_PRIVILEGE_NOT_HELD) =>
            {
                let args = WindowsJunctionArgs::try_from((
                    normalized_original.display.as_str(),
                    normalized_link.display.as_str(),
                ))
                .map_err(Error::Unavailable)?;
                let status = Command::new("cmd.exe")
                    .args(&args.0)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .creation_flags(CREATE_NO_WINDOW)
                    .status()
                    .map_err(|err| Error::Unavailable(err.to_string()))?;
                if status.success() {
                    Ok(())
                } else {
                    Err(Error::Unavailable(format!(
                        "directory junction creation failed with status {status}"
                    )))
                }
            }
            Err(error) => Err(Error::Unavailable(error.to_string())),
        }
    }

    fn canonicalize_root(path: &Path) -> PathBuf {
        let resolved = PathBuf::from(vmux_path::PathIdentity::resolve(path));
        let text = resolved.to_string_lossy();
        WindowsNormalizedPath::try_from(text.as_ref())
            .map(|normalized| PathBuf::from(normalized.display))
            .unwrap_or(resolved)
    }

    fn roots_match(left: &Path, right: &Path) -> bool {
        let lhs = left.to_string_lossy();
        let rhs = right.to_string_lossy();
        WindowsRootMatch::from((lhs.as_ref(), rhs.as_ref())).0
    }

    fn strip_root_prefix(root: &Path, path: &Path) -> Option<PathBuf> {
        let root_text = root.to_string_lossy();
        let path_text = path.to_string_lossy();
        WindowsRootStrip::from((root_text.as_ref(), path_text.as_ref())).0
    }
}

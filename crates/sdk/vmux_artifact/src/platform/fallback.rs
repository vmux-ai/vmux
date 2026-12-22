use std::fs::{File, Metadata, OpenOptions};
#[cfg(not(feature = "jobs"))]
use std::io;
#[cfg(feature = "jobs")]
use std::io::{self, Read};
use std::path::Path;

use super::ArtifactPlatform;

pub(crate) struct Host;

impl ArtifactPlatform for Host {
    fn apply_regular_read_flags(_options: &mut OpenOptions) {}

    fn is_regular_non_reparse(metadata: &Metadata) -> bool {
        let kind = metadata.file_type();
        kind.is_file() && !kind.is_symlink()
    }

    fn create_archive_symlink(_target: &Path, _link: &Path) -> Result<(), String> {
        Err("symbolic links are unsupported on this platform".to_string())
    }

    fn set_archive_mode(_path: &Path, _mode: u32) -> Result<(), String> {
        Ok(())
    }

    fn verify_same_file(_first: &File, _second: &File) -> Result<(), String> {
        Ok(())
    }

    #[cfg(feature = "jobs")]
    fn make_executable(_path: &Path, _metadata: &Metadata) -> Result<(), String> {
        Ok(())
    }

    fn stage_bin_link(target: &Path, temporary: &Path) -> io::Result<()> {
        std::fs::copy(target, temporary)?;
        Ok(())
    }

    fn replace_staged_bin(temporary: &Path, link: &Path) -> io::Result<()> {
        std::fs::rename(temporary, link)
    }

    #[cfg(feature = "jobs")]
    fn matches_copied_bin(path: &Path, expected: &Path, metadata: &Metadata) -> bool {
        if !Self::is_regular_non_reparse(metadata) {
            return false;
        }
        let Ok(exp) = std::fs::metadata(expected) else {
            return false;
        };
        if !exp.is_file() || exp.len() != metadata.len() {
            return false;
        }
        let Ok(mut a) = OpenOptions::new().read(true).open(path) else {
            return false;
        };
        let Ok(mut b) = OpenOptions::new().read(true).open(expected) else {
            return false;
        };
        let (mut buf_a, mut buf_b) = ([0u8; 8192], [0u8; 8192]);
        loop {
            let Ok(n) = a.read(&mut buf_a) else {
                return false;
            };
            let Ok(m) = b.read(&mut buf_b) else {
                return false;
            };
            if n != m || buf_a[..n] != buf_b[..m] {
                return false;
            }
            if n == 0 {
                return true;
            }
        }
    }
}

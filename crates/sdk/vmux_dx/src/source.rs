use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::fs_jobs::{ReadDir, ReadSymlinkMetadata};

pub struct Source(PathBuf);

impl Source {
    pub fn bootstrap_dirs(root: &Path) -> Vec<String> {
        BootstrapDirs(root).read()
    }

    pub fn paths(root: &Path, canceled: &impl Fn() -> bool) -> std::io::Result<Vec<PathBuf>> {
        BootstrapDirs(root).paths(canceled)
    }

    pub fn key(root: &Path, canceled: impl Fn() -> bool) -> std::io::Result<String> {
        Self(root.to_path_buf()).digest(&canceled)
    }

    fn digest(&self, canceled: &impl Fn() -> bool) -> std::io::Result<String> {
        let mut hash = Sha256::new();
        let mut total = 0usize;
        for path in Self::paths(&self.0, canceled)? {
            if canceled() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::Interrupted,
                    "CLI bootstrap canceled",
                ));
            }
            hash.update(
                path.strip_prefix(&self.0)
                    .map_err(|_| {
                        std::io::Error::other("CLI bootstrap path escaped workspace root")
                    })?
                    .as_os_str()
                    .as_encoded_bytes(),
            );
            hash.update([0]);
            let (file, metadata) =
                crate::platform::OpenedReadNofollowNonblockWithMetadata::try_from(path.as_ref())
                    .map(|value| value.0)?;
            if !metadata.is_file() {
                return Err(std::io::Error::other(
                    "CLI compiler input must be a regular file",
                ));
            }
            let mut file = file.take(16 * 1024 * 1024 + 1);
            let mut size = 0usize;
            let mut bytes = [0u8; 65536];
            loop {
                if canceled() {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::Interrupted,
                        "CLI bootstrap canceled",
                    ));
                }
                let count = file.read(&mut bytes)?;
                if count == 0 {
                    break;
                }
                size += count;
                total += count;
                if size > 16 * 1024 * 1024 || total > 64 * 1024 * 1024 {
                    return Err(std::io::Error::other(
                        "CLI compiler input exceeds its byte bound",
                    ));
                }
                hash.update(&bytes[..count]);
            }
            hash.update([0]);
        }
        Ok(format!("{:x}", hash.finalize()))
    }
}

struct BootstrapDirs<'a>(&'a Path);

impl BootstrapDirs<'_> {
    fn read(&self) -> Vec<String> {
        let Ok((file, metadata)) =
            crate::platform::OpenedReadNofollowNonblockWithMetadata::try_from(
                self.0.join("vmux.toml").as_ref(),
            )
            .map(|value| value.0)
        else {
            return Vec::new();
        };
        if !metadata.is_file() {
            return Vec::new();
        }
        let mut bytes = Vec::new();
        if file.take(1024 * 1024 + 1).read_to_end(&mut bytes).is_err() || bytes.len() > 1024 * 1024
        {
            return Vec::new();
        }
        let Ok(manifest) = String::from_utf8(bytes) else {
            return Vec::new();
        };
        let Some((_, rest)) = manifest.split_once("bootstrap_crates") else {
            return Vec::new();
        };
        let Some((_, after)) = rest.split_once('[') else {
            return Vec::new();
        };
        let Some((mut cursor, _)) = after.split_once(']') else {
            return Vec::new();
        };
        let mut dirs = Vec::new();
        while let Some((_, tail)) = cursor.split_once('"') {
            let Some((raw_entry, next)) = tail.split_once('"') else {
                break;
            };
            let entry = raw_entry.trim();
            if !entry.is_empty() {
                dirs.push(entry.to_owned());
            }
            cursor = next;
        }
        dirs
    }

    fn paths(&self, canceled: &impl Fn() -> bool) -> std::io::Result<Vec<PathBuf>> {
        if canceled() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "CLI bootstrap canceled",
            ));
        }
        let mut paths = vec![self.0.join("Cargo.toml"), self.0.join("Cargo.lock")];
        let vmux_toml = self.0.join("vmux.toml");
        if vmux_toml.is_file() {
            paths.push(vmux_toml);
        }
        let mut directories = 0usize;
        for relative in Source::bootstrap_dirs(self.0) {
            let mut components = Path::new(&relative).components();
            let valid = components.clone().next().is_some()
                && components.all(|component| matches!(component, std::path::Component::Normal(_)));
            if !valid {
                continue;
            }
            let directory = self.0.join(&relative);
            if !ReadSymlinkMetadata::try_from(directory.clone())
                .is_ok_and(|meta| meta.0.file_type().is_dir())
            {
                continue;
            }
            paths.push(directory.join("Cargo.toml"));
            SourceTreeWalk {
                paths: &mut paths,
                directories: &mut directories,
            }
            .walk(&directory.join("src"), 0, canceled)?;
            let build = directory.join("build.rs");
            if build.is_file() {
                paths.push(build);
            }
        }
        for name in ["rust-toolchain.toml", "rust-toolchain", "tool-versions.env"] {
            let path = self.0.join(name);
            if path.is_file() {
                paths.push(path);
            }
        }
        paths.sort();
        Ok(paths)
    }
}

struct SourceTreeWalk<'a> {
    paths: &'a mut Vec<PathBuf>,
    directories: &'a mut usize,
}

impl SourceTreeWalk<'_> {
    fn walk(
        &mut self,
        path: &Path,
        depth: usize,
        canceled: &impl Fn() -> bool,
    ) -> std::io::Result<()> {
        if canceled() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "CLI bootstrap canceled",
            ));
        }
        *self.directories += 1;
        if depth >= 32 || *self.directories > 8192 || self.paths.len() > 8192 {
            return Err(std::io::Error::other(
                "CLI source tree exceeds its traversal bound",
            ));
        }
        for entry in ReadDir::try_from(path.to_path_buf())?.0 {
            if canceled() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::Interrupted,
                    "CLI bootstrap canceled",
                ));
            }
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                self.walk(&entry.path(), depth + 1, canceled)?;
            } else if kind.is_file()
                && matches!(
                    entry.path().extension().and_then(|value| value.to_str()),
                    Some("rs" | "ron")
                )
            {
                self.paths.push(entry.path());
                if self.paths.len() > 8192 {
                    return Err(std::io::Error::other(
                        "CLI source tree exceeds its entry bound",
                    ));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bootstrap_paths_ignore_absolute_and_parent_escape_entries() {
        let temp = tempfile::tempdir().unwrap();
        let workspace = temp.path().join("workspace");
        let outside = temp.path().join("outside");
        std::fs::create_dir_all(outside.join("src")).unwrap();
        std::fs::write(outside.join("Cargo.toml"), "[package]\nname = \"evil\"\n").unwrap();
        std::fs::write(outside.join("src/lib.rs"), "pub fn evil() {}\n").unwrap();
        std::fs::create_dir_all(&workspace).unwrap();
        std::fs::write(workspace.join("Cargo.toml"), "[workspace]\n").unwrap();
        std::fs::write(workspace.join("Cargo.lock"), "").unwrap();
        std::fs::write(
            workspace.join("vmux.toml"),
            format!(
                "bootstrap_crates = [\"{}\", \"../outside\"]\n",
                outside.display()
            ),
        )
        .unwrap();

        let paths = Source::paths(&workspace, &|| false).unwrap();
        assert!(paths.iter().all(|path| path.starts_with(&workspace)));
        assert!(Source::key(&workspace, || false).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn bootstrap_dirs_does_not_block_on_fifo_manifest() {
        let temp = tempfile::tempdir().unwrap();
        let fifo = temp.path().join("vmux.toml");
        let c_fifo = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert!(Source::bootstrap_dirs(temp.path()).is_empty());
    }
}

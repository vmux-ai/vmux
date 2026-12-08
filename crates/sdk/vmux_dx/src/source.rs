use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

pub struct Source(PathBuf);

impl Source {
    #[allow(dead_code)]
    pub fn bootstrap_dirs(root: &Path) -> Vec<String> {
        BootstrapDirs(root).read()
    }

    #[allow(dead_code)]
    pub fn paths(root: &Path, canceled: &impl Fn() -> bool) -> std::io::Result<Vec<PathBuf>> {
        BootstrapDirs(root).paths(canceled)
    }

    pub fn key(root: &Path, canceled: impl Fn() -> bool) -> std::io::Result<String> {
        Self(root.to_path_buf()).digest(&canceled)
    }

    fn digest(&self, canceled: &impl Fn() -> bool) -> std::io::Result<String> {
        let mut hash = Sha256::new();
        let mut total = 0usize;
        for path in BootstrapDirs(&self.0).paths(canceled)? {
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
            let file = crate::driver::source::SourceFsIo::open_regular_nofollow(&path)?;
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
        let Ok(manifest) =
            crate::driver::source::SourceFsIo::read_to_string(&self.0.join("vmux.toml"))
        else {
            return Vec::new();
        };
        let Some(pos) = manifest.find("bootstrap_crates") else {
            return Vec::new();
        };
        let rest = &manifest[pos..];
        let Some(open) = rest.find('[') else {
            return Vec::new();
        };
        let after = &rest[open + 1..];
        let Some(close) = after.find(']') else {
            return Vec::new();
        };
        let mut dirs = Vec::new();
        let mut cursor = &after[..close];
        while let Some(start) = cursor.find('"') {
            let tail = &cursor[start + 1..];
            let Some(end) = tail.find('"') else {
                break;
            };
            let entry = tail[..end].trim();
            if !entry.is_empty() {
                dirs.push(entry.to_owned());
            }
            cursor = &tail[end + 1..];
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
        for relative in self.read() {
            let mut components = Path::new(&relative).components();
            let valid = components.clone().next().is_some()
                && components.all(|component| matches!(component, std::path::Component::Normal(_)));
            if !valid {
                continue;
            }
            let directory = self.0.join(&relative);
            if !crate::driver::source::SourceFsIo::is_regular_dir(&directory) {
                continue;
            }
            paths.push(directory.join("Cargo.toml"));
            crate::driver::source::SourceFsIo::walk_source_files(
                &directory.join("src"),
                &mut paths,
                0,
                &mut directories,
                canceled,
            )?;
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

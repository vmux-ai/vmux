use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::fs_jobs::{ReadDir, ReadSymlinkMetadata};
use crate::platform::OpenedReadNofollowNonblockWithMetadata;

pub struct Source(pub String);

impl<F: Fn() -> bool> TryFrom<(&Path, F)> for Source {
    type Error = io::Error;

    fn try_from((root, canceled): (&Path, F)) -> io::Result<Self> {
        let mut hash = Sha256::new();
        let mut total = 0usize;
        for path in SourcePaths::try_from((root, &canceled))?.0 {
            if canceled() {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "CLI bootstrap canceled",
                ));
            }
            hash.update(
                path.strip_prefix(root)
                    .map_err(|_| io::Error::other("CLI bootstrap path escaped workspace root"))?
                    .as_os_str()
                    .as_encoded_bytes(),
            );
            hash.update([0]);
            let (file, metadata) =
                OpenedReadNofollowNonblockWithMetadata::try_from(path.as_ref())?.0;
            if !metadata.is_file() {
                return Err(io::Error::other(
                    "CLI compiler input must be a regular file",
                ));
            }
            let mut file = file.take(16 * 1024 * 1024 + 1);
            let mut size = 0usize;
            let mut bytes = [0u8; 65536];
            loop {
                if canceled() {
                    return Err(io::Error::new(
                        io::ErrorKind::Interrupted,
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
                    return Err(io::Error::other(
                        "CLI compiler input exceeds its byte bound",
                    ));
                }
                hash.update(&bytes[..count]);
            }
            hash.update([0]);
        }
        Ok(Self(format!("{:x}", hash.finalize())))
    }
}

pub struct BootstrapDirs(pub Vec<String>);

impl From<&Path> for BootstrapDirs {
    fn from(root: &Path) -> Self {
        let Ok(OpenedReadNofollowNonblockWithMetadata((file, metadata))) =
            OpenedReadNofollowNonblockWithMetadata::try_from(root.join("vmux.toml").as_ref())
        else {
            return Self(Vec::new());
        };
        if !metadata.is_file() {
            return Self(Vec::new());
        }
        let mut bytes = Vec::new();
        if file.take(1024 * 1024 + 1).read_to_end(&mut bytes).is_err() || bytes.len() > 1024 * 1024
        {
            return Self(Vec::new());
        }
        let Ok(manifest) = String::from_utf8(bytes) else {
            return Self(Vec::new());
        };
        let Some((_, rest)) = manifest.split_once("bootstrap_crates") else {
            return Self(Vec::new());
        };
        let Some((_, after)) = rest.split_once('[') else {
            return Self(Vec::new());
        };
        let Some((mut cursor, _)) = after.split_once(']') else {
            return Self(Vec::new());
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
        Self(dirs)
    }
}

pub struct SourcePaths(pub Vec<PathBuf>);

impl<F: Fn() -> bool> TryFrom<(&Path, &F)> for SourcePaths {
    type Error = io::Error;

    fn try_from((root, canceled): (&Path, &F)) -> io::Result<Self> {
        if canceled() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "CLI bootstrap canceled",
            ));
        }
        let mut paths = vec![root.join("Cargo.toml"), root.join("Cargo.lock")];
        let vmux_toml = root.join("vmux.toml");
        if vmux_toml.is_file() {
            paths.push(vmux_toml);
        }
        let mut directories = 0usize;
        for relative in BootstrapDirs::from(root).0 {
            let mut components = Path::new(&relative).components();
            let valid = components.clone().next().is_some()
                && components.all(|component| matches!(component, Component::Normal(_)));
            if !valid {
                continue;
            }
            let directory = root.join(&relative);
            if !ReadSymlinkMetadata::try_from(directory.clone())
                .is_ok_and(|meta| meta.0.file_type().is_dir())
            {
                continue;
            }
            paths.push(directory.join("Cargo.toml"));
            let src = directory.join("src");
            let walked =
                SourceTree::try_from((src.as_path(), &mut directories, paths.len(), canceled))?.0;
            paths.extend(walked);
            let build = directory.join("build.rs");
            if build.is_file() {
                paths.push(build);
            }
        }
        for name in ["rust-toolchain.toml", "rust-toolchain", "tool-versions.env"] {
            let path = root.join(name);
            if path.is_file() {
                paths.push(path);
            }
        }
        paths.sort();
        Ok(Self(paths))
    }
}

struct SourceTree(Vec<PathBuf>);

impl<F: Fn() -> bool> TryFrom<(&Path, &mut usize, usize, &F)> for SourceTree {
    type Error = io::Error;

    fn try_from(
        (root, directories, existing, canceled): (&Path, &mut usize, usize, &F),
    ) -> io::Result<Self> {
        let mut collected = Vec::new();
        let mut stack = vec![(root.to_path_buf(), 0usize)];
        while let Some((path, depth)) = stack.pop() {
            if canceled() {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "CLI bootstrap canceled",
                ));
            }
            *directories += 1;
            if depth >= 32 || *directories > 8192 || existing + collected.len() > 8192 {
                return Err(io::Error::other(
                    "CLI source tree exceeds its traversal bound",
                ));
            }
            for entry in ReadDir::try_from(path)?.0 {
                if canceled() {
                    return Err(io::Error::new(
                        io::ErrorKind::Interrupted,
                        "CLI bootstrap canceled",
                    ));
                }
                let entry = entry?;
                let kind = entry.file_type()?;
                if kind.is_dir() {
                    stack.push((entry.path(), depth + 1));
                } else if kind.is_file()
                    && matches!(
                        entry.path().extension().and_then(|value| value.to_str()),
                        Some("rs" | "ron")
                    )
                {
                    collected.push(entry.path());
                    if existing + collected.len() > 8192 {
                        return Err(io::Error::other("CLI source tree exceeds its entry bound"));
                    }
                }
            }
        }
        Ok(Self(collected))
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::ffi::CString;
    use std::fs;

    use super::*;

    #[test]
    fn bootstrap_paths_ignore_absolute_and_parent_escape_entries() {
        let temp = tempfile::tempdir().unwrap();
        let workspace = temp.path().join("workspace");
        let outside = temp.path().join("outside");
        fs::create_dir_all(outside.join("src")).unwrap();
        fs::write(outside.join("Cargo.toml"), "[package]\nname = \"evil\"\n").unwrap();
        fs::write(outside.join("src/lib.rs"), "pub fn evil() {}\n").unwrap();
        fs::create_dir_all(&workspace).unwrap();
        fs::write(workspace.join("Cargo.toml"), "[workspace]\n").unwrap();
        fs::write(workspace.join("Cargo.lock"), "").unwrap();
        fs::write(
            workspace.join("vmux.toml"),
            format!(
                "bootstrap_crates = [\"{}\", \"../outside\"]\n",
                outside.display()
            ),
        )
        .unwrap();

        let paths = SourcePaths::try_from((workspace.as_path(), &|| false))
            .unwrap()
            .0;
        assert!(paths.iter().all(|path| path.starts_with(&workspace)));
        assert!(Source::try_from((workspace.as_path(), || false)).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn bootstrap_dirs_does_not_block_on_fifo_manifest() {
        let temp = tempfile::tempdir().unwrap();
        let fifo = temp.path().join("vmux.toml");
        let c_fifo = CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert!(BootstrapDirs::from(temp.path()).0.is_empty());
    }
}

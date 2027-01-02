use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct RawNote {
    pub path: PathBuf,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct RawSnapshot {
    pub root: PathBuf,
    pub files: Vec<RawNote>,
}

impl RawSnapshot {
    const MAX_NOTES: usize = 2_048;
    const MAX_NOTE_BYTES: u64 = 2 * 1024 * 1024;
    const MAX_DEPTH: usize = 16;
}

impl TryFrom<&Path> for RawSnapshot {
    type Error = io::Error;

    fn try_from(root: &Path) -> io::Result<Self> {
        fs::create_dir_all(root)?;
        let root = root.canonicalize()?;
        let mut paths = Vec::new();
        let mut stack = vec![(root.clone(), 0usize)];
        while let Some((directory, depth)) = stack.pop() {
            if depth > Self::MAX_DEPTH || paths.len() >= Self::MAX_NOTES {
                continue;
            }
            let mut entries = fs::read_dir(&directory)?.flatten().collect::<Vec<_>>();
            entries.sort_by_key(|entry| entry.file_name().to_string_lossy().to_lowercase());
            let mut pending = Vec::new();
            for entry in entries {
                if paths.len() >= Self::MAX_NOTES {
                    break;
                }
                if entry.file_name().to_string_lossy().starts_with('.') {
                    continue;
                }
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                if kind.is_symlink() {
                    continue;
                }
                let path = entry.path();
                if kind.is_dir() {
                    pending.push((path, depth + 1));
                } else if kind.is_file()
                    && path
                        .extension()
                        .and_then(|extension| extension.to_str())
                        .is_some_and(|extension| {
                            extension.eq_ignore_ascii_case("md")
                                || extension.eq_ignore_ascii_case("markdown")
                                || extension.eq_ignore_ascii_case("mdx")
                        })
                {
                    paths.push(path);
                }
            }
            stack.extend(pending.into_iter().rev());
        }
        let mut files = Vec::with_capacity(paths.len());
        for path in paths {
            let Ok(text) = String::try_from(vmux_path::BoundedRegular(
                path.as_ref(),
                Self::MAX_NOTE_BYTES,
            )) else {
                continue;
            };
            files.push(RawNote { path, text });
        }
        Ok(Self { root, files })
    }
}

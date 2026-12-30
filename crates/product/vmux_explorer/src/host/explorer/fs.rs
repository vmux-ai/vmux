use std::path::{Component, Path, PathBuf};

use crate::storage::ExplorerStorage;

pub(super) struct ExplorerFs {
    pub(super) path: PathBuf,
    pub(super) is_dir: bool,
}

impl TryFrom<(&Path, &Path, &str, bool)> for ExplorerFs {
    type Error = String;

    fn try_from((root, parent, name, is_dir): (&Path, &Path, &str, bool)) -> Result<Self, String> {
        let canonical_root = root
            .canonicalize()
            .map_err(|error| format!("Cannot access {}: {error}", root.display()))?;
        let name = EntryName::try_from(name)?.0;
        let parent = parent
            .canonicalize()
            .map_err(|error| format!("Cannot access {}: {error}", parent.display()))?;
        if !parent.starts_with(&canonical_root) {
            return Err("Path is outside the Explorer root".to_string());
        }
        let target = parent.join(name);
        if target.exists() {
            return Err(format!("{} already exists", target.display()));
        }
        if is_dir {
            ExplorerStorage(&target).create_dir()
        } else {
            ExplorerStorage(&target).create_new()
        }
        .map_err(|error| format!("Cannot create {}: {error}", target.display()))?;
        let path = target
            .strip_prefix(&canonical_root)
            .map(|rel| root.join(rel))
            .unwrap_or(target);
        Ok(Self { path, is_dir })
    }
}

impl TryFrom<(&Path, &Path, &str)> for ExplorerFs {
    type Error = String;

    fn try_from((root, path, name): (&Path, &Path, &str)) -> Result<Self, String> {
        let canonical_root = root
            .canonicalize()
            .map_err(|error| format!("Cannot access {}: {error}", root.display()))?;
        let name = EntryName::try_from(name)?.0;
        let parent = path
            .parent()
            .ok_or_else(|| "Explorer root cannot be changed".to_string())?;
        let parent = parent
            .canonicalize()
            .map_err(|error| format!("Cannot access {}: {error}", parent.display()))?;
        if !parent.starts_with(&canonical_root) {
            return Err("Path is outside the Explorer root".to_string());
        }
        let file_name = path
            .file_name()
            .ok_or_else(|| "Explorer root cannot be changed".to_string())?;
        let source = parent.join(file_name);
        let metadata = ExplorerStorage(&source)
            .symlink_metadata()
            .map_err(|error| format!("Cannot access {}: {error}", source.display()))?;
        let target = source
            .parent()
            .ok_or_else(|| "Explorer root cannot be changed".to_string())?
            .join(name);
        if target == source {
            let path = target
                .strip_prefix(&canonical_root)
                .map(|rel| root.join(rel))
                .unwrap_or(target);
            return Ok(Self {
                path,
                is_dir: metadata.is_dir(),
            });
        }
        if let Ok(target_meta) = ExplorerStorage(&target).symlink_metadata() {
            let same_name = source
                .file_name()
                .and_then(|s| s.to_str())
                .zip(target.file_name().and_then(|t| t.to_str()))
                .is_some_and(|(s, t)| s != t && s.to_lowercase() == t.to_lowercase());
            let case_only = same_name
                && crate::platform::SameEntry::from((
                    source.as_path(),
                    target.as_path(),
                    &metadata,
                    &target_meta,
                ))
                .0;
            if !case_only {
                return Err(format!("{} already exists", target.display()));
            }
        }
        ExplorerStorage(&source)
            .rename_to(&target)
            .map_err(|error| format!("Cannot rename {}: {error}", source.display()))?;
        let path = target
            .strip_prefix(&canonical_root)
            .map(|rel| root.join(rel))
            .unwrap_or(target);
        Ok(Self {
            path,
            is_dir: metadata.is_dir(),
        })
    }
}

impl TryFrom<(&Path, &Path)> for ExplorerFs {
    type Error = String;

    fn try_from((root, path): (&Path, &Path)) -> Result<Self, String> {
        let canonical_root = root
            .canonicalize()
            .map_err(|error| format!("Cannot access {}: {error}", root.display()))?;
        let parent = path
            .parent()
            .ok_or_else(|| "Explorer root cannot be changed".to_string())?;
        let parent = parent
            .canonicalize()
            .map_err(|error| format!("Cannot access {}: {error}", parent.display()))?;
        if !parent.starts_with(&canonical_root) {
            return Err("Path is outside the Explorer root".to_string());
        }
        let file_name = path
            .file_name()
            .ok_or_else(|| "Explorer root cannot be changed".to_string())?;
        let source = parent.join(file_name);
        let metadata = ExplorerStorage(&source)
            .symlink_metadata()
            .map_err(|error| format!("Cannot access {}: {error}", source.display()))?;
        let is_dir = metadata.is_dir() && !metadata.file_type().is_symlink();
        if is_dir {
            ExplorerStorage(&source).remove_dir_all()
        } else {
            ExplorerStorage(&source).remove_file()
        }
        .map_err(|error| format!("Cannot delete {}: {error}", source.display()))?;
        let parent = source
            .parent()
            .ok_or_else(|| "Explorer root cannot be changed".to_string())?
            .to_path_buf();
        let path = parent
            .strip_prefix(&canonical_root)
            .map(|rel| root.join(rel))
            .unwrap_or(parent);
        Ok(Self { path, is_dir })
    }
}

struct EntryName<'a>(&'a str);

impl<'a> TryFrom<&'a str> for EntryName<'a> {
    type Error = String;

    fn try_from(name: &'a str) -> Result<Self, Self::Error> {
        let name = name.trim();
        let mut components = Path::new(name).components();
        match (components.next(), components.next()) {
            (Some(Component::Normal(_)), None) => Ok(Self(name)),
            _ => Err("Name must be one file or folder name".to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::fs::{read_dir, read_to_string, write};

    use super::*;

    #[test]
    fn creates_renames_and_deletes_entries() {
        let tmp = vmux_test::TempDir::new("vmux-exp-src-host-explorer-fs").unwrap();
        let root = tmp.path();
        let file = ExplorerFs::try_from((root, root, "a.txt", false))
            .unwrap()
            .path;
        assert!(file.is_file());
        let renamed = ExplorerFs::try_from((root, file.as_path(), "b.txt")).unwrap();
        assert!(!renamed.is_dir);
        assert!(renamed.path.is_file());
        ExplorerFs::try_from((root, renamed.path.as_path())).unwrap();
        assert!(!renamed.path.exists());

        let dir = ExplorerFs::try_from((root, root, "src", true))
            .unwrap()
            .path;
        write(dir.join("lib.rs"), "").unwrap();
        let renamed = ExplorerFs::try_from((root, dir.as_path(), "source")).unwrap();
        assert!(renamed.is_dir);
        ExplorerFs::try_from((root, renamed.path.as_path())).unwrap();
        assert!(!renamed.path.exists());
    }

    #[test]
    fn rejects_nested_names_and_outside_paths() {
        let tmp = vmux_test::TempDir::new("vmux-exp-src-host-explorer-fs").unwrap();
        let outside = vmux_test::TempDir::new("vmux-exp-src-host-explorer-fs").unwrap();
        assert!(ExplorerFs::try_from((tmp.path(), tmp.path(), "a/b", false)).is_err());
        assert!(ExplorerFs::try_from((tmp.path(), outside.path(), "x", false)).is_err());
    }

    #[test]
    fn rejects_root_mutation() {
        let tmp = vmux_test::TempDir::new("vmux-exp-src-host-explorer-fs").unwrap();
        assert!(ExplorerFs::try_from((tmp.path(), tmp.path(), "other")).is_err());
        assert!(ExplorerFs::try_from((tmp.path(), tmp.path())).is_err());
    }

    #[test]
    fn case_only_rename_succeeds_while_distinct_target_is_rejected() {
        let tmp = vmux_test::TempDir::new("vmux-exp-src-host-explorer-fs").unwrap();
        let root = tmp.path();
        let file = ExplorerFs::try_from((root, root, "readme.txt", false))
            .unwrap()
            .path;
        write(&file, "hello").unwrap();

        let renamed = ExplorerFs::try_from((root, file.as_path(), "Readme.txt")).unwrap();
        assert!(!renamed.is_dir);
        assert_eq!(renamed.path.file_name().unwrap(), "Readme.txt");
        assert_eq!(read_to_string(&renamed.path).unwrap(), "hello");
        let entries: Vec<_> = read_dir(root)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(entries, vec![OsString::from("Readme.txt")]);

        let other = ExplorerFs::try_from((root, root, "other.txt", false))
            .unwrap()
            .path;
        assert!(ExplorerFs::try_from((root, other.as_path(), "Readme.txt")).is_err());

        let dir = ExplorerFs::try_from((root, root, "notes", true))
            .unwrap()
            .path;
        let renamed_dir = ExplorerFs::try_from((root, dir.as_path(), "Notes")).unwrap();
        assert!(renamed_dir.is_dir);
        assert_eq!(renamed_dir.path.file_name().unwrap(), "Notes");
    }
}

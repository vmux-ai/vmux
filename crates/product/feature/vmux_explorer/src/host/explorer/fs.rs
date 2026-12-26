use std::path::{Component, Path, PathBuf};

use crate::storage::ExplorerStorage;

struct RenameTarget<'a> {
    source: &'a Path,
    target: &'a Path,
}

impl RenameTarget<'_> {
    fn is_case_only(
        &self,
        source_meta: &std::fs::Metadata,
        target_meta: &std::fs::Metadata,
    ) -> bool {
        let same_name = self
            .source
            .file_name()
            .and_then(|s| s.to_str())
            .zip(self.target.file_name().and_then(|t| t.to_str()))
            .is_some_and(|(s, t)| s != t && s.to_lowercase() == t.to_lowercase());
        if !same_name {
            return false;
        }
        crate::platform::SameEntry::from((self.source, self.target, source_meta, target_meta)).0
    }
}

struct ExplorerRoot {
    original: PathBuf,
    canonical: PathBuf,
}

impl ExplorerRoot {
    fn open(root: &Path) -> Result<Self, String> {
        let canonical = root
            .canonicalize()
            .map_err(|error| format!("Cannot access {}: {error}", root.display()))?;
        Ok(Self {
            original: root.to_path_buf(),
            canonical,
        })
    }

    fn rebase(&self, path: PathBuf) -> PathBuf {
        path.strip_prefix(&self.canonical)
            .map(|rel| self.original.join(rel))
            .unwrap_or(path)
    }
}

pub(super) struct ExplorerFs {
    root: ExplorerRoot,
}

impl ExplorerFs {
    pub(super) fn new(root: &Path) -> Result<Self, String> {
        Ok(Self {
            root: ExplorerRoot::open(root)?,
        })
    }

    pub(super) fn create(
        &self,
        parent: &Path,
        name: &str,
        is_dir: bool,
    ) -> Result<PathBuf, String> {
        let name = EntryName::try_from(name)?.0;
        let parent = self.parent(parent)?;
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
        Ok(self.root.rebase(target))
    }

    pub(super) fn rename(&self, path: &Path, name: &str) -> Result<(PathBuf, bool), String> {
        let name = EntryName::try_from(name)?.0;
        let source = self.source(path)?;
        let metadata = ExplorerStorage(&source)
            .symlink_metadata()
            .map_err(|error| format!("Cannot access {}: {error}", source.display()))?;
        let target = source
            .parent()
            .ok_or_else(|| "Explorer root cannot be changed".to_string())?
            .join(name);
        if target == source {
            return Ok((self.root.rebase(target), metadata.is_dir()));
        }
        if let Ok(target_meta) = ExplorerStorage(&target).symlink_metadata()
            && !(RenameTarget {
                source: &source,
                target: &target,
            })
            .is_case_only(&metadata, &target_meta)
        {
            return Err(format!("{} already exists", target.display()));
        }
        ExplorerStorage(&source)
            .rename_to(&target)
            .map_err(|error| format!("Cannot rename {}: {error}", source.display()))?;
        Ok((self.root.rebase(target), metadata.is_dir()))
    }

    pub(super) fn delete(&self, path: &Path) -> Result<(PathBuf, bool), String> {
        let source = self.source(path)?;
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
        Ok((self.root.rebase(parent), is_dir))
    }

    fn parent(&self, parent: &Path) -> Result<PathBuf, String> {
        let parent = parent
            .canonicalize()
            .map_err(|error| format!("Cannot access {}: {error}", parent.display()))?;
        if !parent.starts_with(&self.root.canonical) {
            return Err("Path is outside the Explorer root".to_string());
        }
        Ok(parent)
    }

    fn source(&self, path: &Path) -> Result<PathBuf, String> {
        let parent = path
            .parent()
            .ok_or_else(|| "Explorer root cannot be changed".to_string())?;
        let parent = self.parent(parent)?;
        let name = path
            .file_name()
            .ok_or_else(|| "Explorer root cannot be changed".to_string())?;
        let source = parent.join(name);
        ExplorerStorage(&source)
            .symlink_metadata()
            .map_err(|error| format!("Cannot access {}: {error}", source.display()))?;
        Ok(source)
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
    use super::*;

    #[test]
    fn creates_renames_and_deletes_entries() {
        let tmp = vmux_test::TestTempDir::new("vmux-exp-src-host-explorer-fs").unwrap();
        let root = tmp.path();
        let fs = ExplorerFs::new(root).unwrap();
        let file = fs.create(root, "a.txt", false).unwrap();
        assert!(file.is_file());
        let (renamed, is_dir) = fs.rename(&file, "b.txt").unwrap();
        assert!(!is_dir);
        assert!(renamed.is_file());
        fs.delete(&renamed).unwrap();
        assert!(!renamed.exists());

        let dir = fs.create(root, "src", true).unwrap();
        std::fs::write(dir.join("lib.rs"), "").unwrap();
        let (renamed, is_dir) = fs.rename(&dir, "source").unwrap();
        assert!(is_dir);
        fs.delete(&renamed).unwrap();
        assert!(!renamed.exists());
    }

    #[test]
    fn rejects_nested_names_and_outside_paths() {
        let tmp = vmux_test::TestTempDir::new("vmux-exp-src-host-explorer-fs").unwrap();
        let outside = vmux_test::TestTempDir::new("vmux-exp-src-host-explorer-fs").unwrap();
        let fs = ExplorerFs::new(tmp.path()).unwrap();
        assert!(fs.create(tmp.path(), "a/b", false).is_err());
        assert!(fs.create(outside.path(), "x", false).is_err());
    }

    #[test]
    fn rejects_root_mutation() {
        let tmp = vmux_test::TestTempDir::new("vmux-exp-src-host-explorer-fs").unwrap();
        let fs = ExplorerFs::new(tmp.path()).unwrap();
        assert!(fs.rename(tmp.path(), "other").is_err());
        assert!(fs.delete(tmp.path()).is_err());
    }

    #[test]
    fn case_only_rename_succeeds_while_distinct_target_is_rejected() {
        let tmp = vmux_test::TestTempDir::new("vmux-exp-src-host-explorer-fs").unwrap();
        let root = tmp.path();
        let fs = ExplorerFs::new(root).unwrap();
        let file = fs.create(root, "readme.txt", false).unwrap();
        std::fs::write(&file, "hello").unwrap();

        let (renamed, is_dir) = fs.rename(&file, "Readme.txt").unwrap();
        assert!(!is_dir);
        assert_eq!(renamed.file_name().unwrap(), "Readme.txt");
        assert_eq!(std::fs::read_to_string(&renamed).unwrap(), "hello");
        let entries: Vec<_> = std::fs::read_dir(root)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(entries, vec![std::ffi::OsString::from("Readme.txt")]);

        let other = fs.create(root, "other.txt", false).unwrap();
        assert!(fs.rename(&other, "Readme.txt").is_err());

        let dir = fs.create(root, "notes", true).unwrap();
        let (renamed_dir, is_dir) = fs.rename(&dir, "Notes").unwrap();
        assert!(is_dir);
        assert_eq!(renamed_dir.file_name().unwrap(), "Notes");
    }
}

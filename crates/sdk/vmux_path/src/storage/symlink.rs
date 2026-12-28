use std::ffi::OsString;
use std::fs;
use std::path::{Component, Path, PathBuf};

pub(crate) struct SymlinkResolver<'a>(pub(crate) &'a Path);

impl SymlinkResolver<'_> {
    fn read_link_target(path: &Path) -> Option<PathBuf> {
        let meta = fs::symlink_metadata(path).ok()?;
        if !meta.file_type().is_symlink() {
            return None;
        }
        fs::read_link(path).ok()
    }

    pub(crate) fn resolve_through_existing_ancestor(&self) -> Option<PathBuf> {
        let path = self.0;
        if let Ok(canonical) = path.canonicalize() {
            return Some(canonical);
        }

        let mut resolved = PathBuf::new();
        let mut pending: Vec<OsString> = path
            .components()
            .rev()
            .map(|component| component.as_os_str().to_os_string())
            .collect();
        let mut hops = 0usize;

        while let Some(item) = pending.pop() {
            match Path::new(&item).components().next() {
                None | Some(Component::CurDir) => {}
                Some(Component::Prefix(_)) => {
                    resolved = PathBuf::from(&item);
                }
                Some(Component::RootDir) => {
                    if resolved
                        .components()
                        .next()
                        .is_some_and(|component| matches!(component, Component::Prefix(_)))
                    {
                        resolved.push(&item);
                    } else {
                        resolved = PathBuf::from(&item);
                    }
                }
                Some(Component::ParentDir) => match resolved.components().next_back() {
                    Some(Component::Normal(_)) => {
                        resolved.pop();
                    }
                    Some(Component::ParentDir) | None if !resolved.is_absolute() => {
                        resolved.push("..");
                    }
                    _ => {}
                },
                Some(Component::Normal(_)) => {
                    resolved.push(&item);
                    if let Some(target) = Self::read_link_target(&resolved) {
                        hops += 1;
                        if hops > 40 {
                            return None;
                        }
                        if target.is_absolute() {
                            resolved.clear();
                        } else {
                            resolved.pop();
                        }
                        pending.extend(
                            target
                                .components()
                                .rev()
                                .map(|component| component.as_os_str().to_os_string()),
                        );
                    }
                }
            }
        }

        if let Ok(canonical) = resolved.canonicalize() {
            return Some(canonical);
        }

        let mut ancestor = resolved.as_path();
        let mut suffix = Vec::<OsString>::new();
        while let Some(parent) = ancestor.parent() {
            if let Some(name) = ancestor.file_name() {
                suffix.push(name.to_os_string());
            }
            if let Ok(mut canonical) = parent.canonicalize() {
                for component in suffix.iter().rev() {
                    canonical.push(component);
                }
                return Some(canonical);
            }
            ancestor = parent;
        }
        Some(resolved)
    }
}

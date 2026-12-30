use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use syn::Item;

use super::condition::{LinuxCovered, PathUnknown};
use super::git::{GitChanges, RevisionText, TreeEntry};

pub(super) struct PortableModules(pub(super) bool);

impl From<(&GitChanges, &str, &Path, &[PathBuf])> for PortableModules {
    fn from((git, revision, target, roots): (&GitChanges, &str, &Path, &[PathBuf])) -> Self {
        let mut visited = BTreeSet::new();
        let mut found = false;
        let mut covered_all = true;
        let mut unknown = false;
        let mut file_stack = Vec::new();
        for root in roots.iter().rev() {
            let Some(directory) = root.parent() else {
                return Self(false);
            };
            file_stack.push((root.clone(), directory.to_path_buf(), true));
        }
        while let Some((path, directory, inherited)) = file_stack.pop() {
            if !visited.insert(path.clone()) {
                unknown = true;
                continue;
            }
            let Some(text_path) = path.to_str() else {
                unknown = true;
                continue;
            };
            let Ok(source) = RevisionText::try_from((git, revision, text_path)).map(|v| v.0) else {
                unknown = true;
                continue;
            };
            let Ok(file) = syn::parse_file(&source) else {
                unknown = true;
                continue;
            };
            let covered = inherited && LinuxCovered::from(file.attrs.as_slice()).0;
            if path == target {
                found = true;
                covered_all &= covered;
                continue;
            }
            let mut item_stack: Vec<(&[Item], PathBuf, bool)> =
                vec![(&file.items, directory, covered)];
            while let Some((items, dir, item_inherited)) = item_stack.pop() {
                for item in items {
                    let Item::Mod(module) = item else {
                        if matches!(item, Item::Macro(_)) {
                            unknown = true;
                        }
                        continue;
                    };
                    if PathUnknown::from(module.attrs.as_slice()).0 {
                        unknown = true;
                        continue;
                    }
                    let child = dir.join(module.ident.to_string());
                    let ordinary = child.with_extension("rs");
                    let mod_rs = child.join("mod.rs");
                    if target != ordinary && target != mod_rs && !target.starts_with(&child) {
                        continue;
                    }
                    let item_covered =
                        item_inherited && LinuxCovered::from(module.attrs.as_slice()).0;
                    if let Some((_, nested)) = &module.content {
                        item_stack.push((nested, child, item_covered));
                        continue;
                    }
                    let mut check_exists = |candidate: &Path| {
                        let Some(candidate_str) = candidate.to_str() else {
                            unknown = true;
                            return false;
                        };
                        match TreeEntry::try_from((git, revision, candidate_str)) {
                            Ok(entry) => !entry.0.is_empty(),
                            Err(_) => {
                                unknown = true;
                                false
                            }
                        }
                    };
                    let ordinary_exists = check_exists(&ordinary);
                    let mod_exists = check_exists(&mod_rs);
                    match (ordinary_exists, mod_exists) {
                        (true, false) => file_stack.push((ordinary, child, item_covered)),
                        (false, true) => file_stack.push((mod_rs, child, item_covered)),
                        _ => unknown = true,
                    }
                }
            }
        }
        Self(found && covered_all && !unknown)
    }
}

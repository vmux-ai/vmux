use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use syn::Item;

use super::condition::{LinuxCovered, PathUnknown};
use super::git::GitChanges;

pub(super) struct Modules<'a> {
    git: &'a GitChanges,
    revision: &'a str,
    target: &'a Path,
    visited: BTreeSet<PathBuf>,
    found: bool,
    covered: bool,
    unknown: bool,
}

impl<'a> Modules<'a> {
    pub(super) fn new(git: &'a GitChanges, revision: &'a str, target: &'a Path) -> Self {
        Self {
            git,
            revision,
            target,
            visited: BTreeSet::new(),
            found: false,
            covered: true,
            unknown: false,
        }
    }

    pub(super) fn portable(mut self, roots: &[PathBuf]) -> bool {
        let mut file_stack = Vec::new();
        for root in roots.iter().rev() {
            let Some(directory) = root.parent() else {
                return false;
            };
            file_stack.push((root.clone(), directory.to_path_buf(), true));
        }
        while let Some((path, directory, inherited)) = file_stack.pop() {
            if !self.visited.insert(path.clone()) {
                self.unknown = true;
                continue;
            }
            let Some(text_path) = path.to_str() else {
                self.unknown = true;
                continue;
            };
            let Ok(source) = self.git.show_text(self.revision, text_path) else {
                self.unknown = true;
                continue;
            };
            let Ok(file) = syn::parse_file(&source) else {
                self.unknown = true;
                continue;
            };
            let covered = inherited && LinuxCovered::from(file.attrs.as_slice()).0;
            if path == self.target {
                self.found = true;
                self.covered &= covered;
                continue;
            }
            let mut item_stack: Vec<(&[Item], PathBuf, bool)> =
                vec![(&file.items, directory, covered)];
            while let Some((items, dir, item_inherited)) = item_stack.pop() {
                for item in items {
                    let Item::Mod(module) = item else {
                        if matches!(item, Item::Macro(_)) {
                            self.unknown = true;
                        }
                        continue;
                    };
                    if PathUnknown::from(module.attrs.as_slice()).0 {
                        self.unknown = true;
                        continue;
                    }
                    let child = dir.join(module.ident.to_string());
                    let ordinary = child.with_extension("rs");
                    let mod_rs = child.join("mod.rs");
                    if self.target != ordinary
                        && self.target != mod_rs
                        && !self.target.starts_with(&child)
                    {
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
                            self.unknown = true;
                            return false;
                        };
                        match self.git.tree_entry(self.revision, candidate_str) {
                            Ok(entry) => !entry.is_empty(),
                            Err(_) => {
                                self.unknown = true;
                                false
                            }
                        }
                    };
                    let ordinary_exists = check_exists(&ordinary);
                    let mod_exists = check_exists(&mod_rs);
                    match (ordinary_exists, mod_exists) {
                        (true, false) => file_stack.push((ordinary, child, item_covered)),
                        (false, true) => file_stack.push((mod_rs, child, item_covered)),
                        _ => self.unknown = true,
                    }
                }
            }
        }
        self.found && self.covered && !self.unknown
    }
}

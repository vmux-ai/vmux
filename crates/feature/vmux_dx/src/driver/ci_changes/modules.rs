use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use syn::Item;

use super::Changes;
use super::condition::Condition;

pub(super) struct Modules<'a> {
    changes: &'a Changes,
    revision: &'a str,
    target: &'a Path,
    visited: BTreeSet<PathBuf>,
    found: bool,
    covered: bool,
    unknown: bool,
}

impl<'a> Modules<'a> {
    pub(super) fn new(changes: &'a Changes, revision: &'a str, target: &'a Path) -> Self {
        Self {
            changes,
            revision,
            target,
            visited: BTreeSet::new(),
            found: false,
            covered: true,
            unknown: false,
        }
    }

    pub(super) fn portable(mut self, roots: &[PathBuf]) -> bool {
        for root in roots {
            let Some(directory) = root.parent() else {
                return false;
            };
            self.file(root, directory, true);
        }
        self.found && self.covered && !self.unknown
    }

    fn file(&mut self, path: &Path, directory: &Path, inherited: bool) {
        if !self.visited.insert(path.to_path_buf()) {
            self.unknown = true;
            return;
        }
        let Ok(file) = self.changes.syntax(self.revision, path) else {
            self.unknown = true;
            return;
        };
        let covered = inherited && Condition::linux_attributes(&file.attrs);
        if path == self.target {
            self.found = true;
            self.covered &= covered;
            return;
        }
        self.items(&file.items, directory, covered);
    }

    fn items(&mut self, items: &[Item], directory: &Path, inherited: bool) {
        for item in items {
            let Item::Mod(module) = item else {
                if matches!(item, Item::Macro(_)) {
                    self.unknown = true;
                }
                continue;
            };
            if Condition::module_path_unknown(&module.attrs) {
                self.unknown = true;
                continue;
            }
            let child = directory.join(module.ident.to_string());
            let ordinary = child.with_extension("rs");
            let mod_rs = child.join("mod.rs");
            if self.target != ordinary && self.target != mod_rs && !self.target.starts_with(&child)
            {
                continue;
            }
            let covered = inherited && Condition::linux_attributes(&module.attrs);
            if let Some((_, items)) = &module.content {
                self.items(items, &child, covered);
                continue;
            }
            let ordinary_exists = self.exists(&ordinary);
            let mod_exists = self.exists(&mod_rs);
            match (ordinary_exists, mod_exists) {
                (true, false) => self.file(&ordinary, &child, covered),
                (false, true) => self.file(&mod_rs, &child, covered),
                _ => self.unknown = true,
            }
        }
    }

    fn exists(&mut self, path: &Path) -> bool {
        let Some(path) = path.to_str() else {
            self.unknown = true;
            return false;
        };
        match self.changes.git(&["ls-tree", self.revision, "--", path]) {
            Ok(output) => !output.stdout.is_empty(),
            Err(_) => {
                self.unknown = true;
                false
            }
        }
    }
}

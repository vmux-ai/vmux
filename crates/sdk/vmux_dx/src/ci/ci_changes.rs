use std::ffi::OsString;
use std::path::{Path, PathBuf};

use git::GitChanges;
use modules::Modules;
use source::Source;

use crate::Result;
use crate::ci::ci_scope::Scope;

mod condition;
mod git;
mod modules;
mod source;

pub struct Changes {
    git: GitChanges,
}

impl Changes {
    pub fn new(root: PathBuf) -> Result<Self> {
        Ok(Self {
            git: GitChanges::new(root)?,
        })
    }

    pub fn run(&self, args: &[OsString]) -> Result<()> {
        let references = References::parse(self.git.default_base(), args)?;
        let Some(base) = references.base else {
            println!("native=true");
            return Ok(());
        };
        let base = self.git.merge_base(&base, &references.head)?;
        let paths = self.git.changed_paths(&base, &references.head)?;
        for path in paths.split_terminator('\0') {
            if self.requires_native(&base, &references.head, path) {
                eprintln!("Native CI required by {path}");
                println!("native=true");
                return Ok(());
            }
        }
        eprintln!("Native CI unchanged: only portable test or documentation inputs changed");
        println!("native=false");
        Ok(())
    }

    fn requires_native(&self, base: &str, head: &str, path: &str) -> bool {
        let file = Path::new(path);
        if file.starts_with("docs") || Scope::policy(file) {
            return false;
        }
        if !file.starts_with("crates") || file.extension().is_none_or(|extension| extension != "rs")
        {
            return true;
        }
        if file.file_name().is_some_and(|name| name == "build.rs") {
            return true;
        }
        if file.parent() == Some(Path::new("crates")) {
            return true;
        }
        let dx_dir = crate::project_config::DxProjectConfig::load(self.git.root())
            .ok()
            .and_then(|config| config.workspace.dx_dir);
        if let Some(dx_dir) = dx_dir
            && file.starts_with(dx_dir)
        {
            return true;
        }
        let Ok(before_tree) = self.git.tree_entry(base, path) else {
            return true;
        };
        let Ok(after_tree) = self.git.tree_entry(head, path) else {
            return true;
        };
        let before_mode = before_tree.get(..6);
        let after_mode = after_tree.get(..6);
        if before_mode != after_mode || !matches!(before_mode, Some(b"100644" | b"100755")) {
            return true;
        }
        let Ok(before) = self
            .git
            .show_text(base, path)
            .and_then(|text| Source::parse(&text))
        else {
            return true;
        };
        let Ok(after) = self
            .git
            .show_text(head, path)
            .and_then(|text| Source::parse(&text))
        else {
            return true;
        };
        if before.changed(&after) {
            return true;
        }
        let Ok(records) = self.git.library_metadata() else {
            return true;
        };
        let Ok(roots) = LibraryRoots::new(self.git.root(), &records).resolve(file) else {
            return true;
        };
        !Modules::new(&self.git, base, file).portable(&roots)
            || !Modules::new(&self.git, head, file).portable(&roots)
    }
}

struct LibraryRoots<'a> {
    root: &'a Path,
    records: &'a str,
}

impl<'a> LibraryRoots<'a> {
    fn new(root: &'a Path, records: &'a str) -> Self {
        Self { root, records }
    }

    fn resolve(&self, file: &Path) -> Result<Vec<PathBuf>> {
        let mut fields = self.records.split_terminator('\0');
        let mut roots = Vec::new();
        let mut depth = 0;
        while let Some(manifest) = fields.next() {
            let source = fields.next().ok_or("Missing Cargo library source")?;
            let directory = Path::new(manifest)
                .parent()
                .ok_or("Missing Cargo package directory")?
                .strip_prefix(self.root)?;
            if !file.starts_with(directory) {
                continue;
            }
            let length = directory.components().count();
            if length < depth {
                continue;
            }
            if length > depth {
                roots.clear();
                depth = length;
            }
            roots.push(Path::new(source).strip_prefix(self.root)?.to_path_buf());
        }
        if roots.is_empty() {
            return Err("Cannot establish the Rust library module roots".into());
        }
        Ok(roots)
    }
}

struct References {
    base: Option<String>,
    head: String,
}

impl References {
    fn parse(mut base: Option<String>, args: &[OsString]) -> Result<Self> {
        let mut head = String::from("HEAD");
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let value = args
                .next()
                .ok_or("Missing native CI comparison reference")?;
            let value = value.to_str().ok_or("Invalid native CI reference")?;
            if value.is_empty() || value.starts_with('-') {
                return Err("Invalid native CI reference".into());
            }
            match arg.to_str() {
                Some("--base") => base = Some(value.to_owned()),
                Some("--head") => head = value.to_owned(),
                _ => return Err(format!("Unknown native CI argument: {arg:?}").into()),
            }
        }
        Ok(Self { base, head })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_test_changes_preserve_the_normal_build() {
        for (before, after) in [
            (
                "fn live() {} #[cfg(test)] mod tests { fn check() { assert!(true); } }",
                "fn live() {} #[cfg(test)] mod tests { fn check() { assert!(false); } }",
            ),
            (
                "fn live() {} #[cfg(test)] fn helper() { one(); }",
                "fn live() {} #[cfg(test)] fn helper() { two(); }",
            ),
            (
                "struct Live; impl Live { fn live() {} #[cfg(test)] fn helper() { one(); } }",
                "struct Live; impl Live { fn live() {} #[cfg(test)] fn helper() { two(); } }",
            ),
            (
                "fn live() { #[cfg(test)] let sample = one(); actual(); }",
                "fn live() { #[cfg(test)] let sample = two(); actual(); }",
            ),
            (
                "#[cfg(test)] use first::Fixture; fn live() {}",
                "#[cfg(test)] use second::Fixture; fn live() {}",
            ),
            (
                "#[cfg(all(test, unix))] fn fixture() { one(); } fn live() {}",
                "#[cfg(all(test, unix))] fn fixture() { two(); } fn live() {}",
            ),
        ] {
            assert!(
                !Source::parse(before)
                    .unwrap()
                    .changed(&Source::parse(after).unwrap()),
                "{after}"
            );
        }
    }

    #[test]
    fn production_or_platform_specific_changes_require_native_validation() {
        for (before, after) in [
            (
                "fn live() { one(); } #[cfg(test)] mod tests {}",
                "fn live() { two(); } #[cfg(test)] mod tests {}",
            ),
            ("#[cfg(test)] fn helper() {}", "fn helper() {}"),
            (
                "#[cfg(any(test, feature = \"shipping\"))] fn live() { one(); }",
                "#[cfg(any(test, feature = \"shipping\"))] fn live() { two(); }",
            ),
            (
                "#[cfg(not(test))] fn live() { one(); }",
                "#[cfg(not(test))] fn live() { two(); }",
            ),
            (
                "#[cfg(test)] mod tests { #[cfg(target_os = \"macos\")] fn check() { one(); } }",
                "#[cfg(test)] mod tests { #[cfg(target_os = \"macos\")] fn check() { two(); } }",
            ),
            (
                "#[cfg(test)] mod tests { #[cfg(feature = \"package\")] fn check() { one(); } }",
                "#[cfg(test)] mod tests { #[cfg(feature = \"package\")] fn check() { two(); } }",
            ),
            (
                "fn live() { let marker = r#\"#[cfg(test)] mod tests { one(); }\"#; }",
                "fn live() { let marker = r#\"#[cfg(test)] mod tests { two(); }\"#; }",
            ),
            ("dsl! { #[cfg(test)] one() }", "dsl! { #[cfg(test)] two() }"),
            (
                "#[cfg(test)] mod tests {} fn live() { one(); }",
                "#[cfg(test)] mod tests {} fn live() { two(); }",
            ),
        ] {
            assert!(
                Source::parse(before)
                    .unwrap()
                    .changed(&Source::parse(after).unwrap()),
                "{after}"
            );
        }
    }

    #[test]
    fn unchanged_platform_tests_do_not_rebuild_for_a_portable_test_edit() {
        let before = "#[cfg(test)] mod tests { #[cfg(target_os = \"macos\")] fn native() { same(); } fn portable() { one(); } }";
        let after = "#[cfg(test)] mod tests { #[cfg(target_os = \"macos\")] fn native() { same(); } fn portable() { two(); } }";
        assert!(
            !Source::parse(before)
                .unwrap()
                .changed(&Source::parse(after).unwrap())
        );
    }

    #[test]
    fn attributes_emitted_by_cfg_attr_preserve_native_test_validation() {
        for attributes in [
            "#[cfg_attr(unix, cfg(target_os = \"macos\"))]",
            "#[cfg_attr(unix, cfg_attr(unix, cfg(target_arch = \"aarch64\")))]",
        ] {
            let before = format!(
                "#[cfg(test)] mod tests {{ {attributes} #[test] fn check() {{ assert!(true); }} }}"
            );
            let after = before.replace("assert!(true)", "assert!(false)");
            assert!(
                Source::parse(&before)
                    .unwrap()
                    .changed(&Source::parse(&after).unwrap()),
                "{attributes}"
            );
        }
    }

    #[test]
    fn cfg_macros_preserve_the_containing_native_test_body() {
        for condition in [
            "target_os = \"macos\"",
            "target_arch = \"aarch64\"",
            "feature = \"package\"",
        ] {
            let before = format!(
                "#[cfg(test)] mod tests {{ #[test] fn check() {{ if cfg!({condition}) {{ assert!(true); }} }} }}"
            );
            let after = before.replace("assert!(true)", "assert!(false)");
            assert!(
                Source::parse(&before)
                    .unwrap()
                    .changed(&Source::parse(&after).unwrap()),
                "{condition}"
            );
        }
    }
}

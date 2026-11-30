use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use modules::Modules;
use source::Source;

use crate::Result;
use crate::execution::Execution;

mod condition;
mod modules;
mod source;

pub struct Changes {
    root: PathBuf,
}

impl Changes {
    pub fn new(root: PathBuf) -> Result<Self> {
        Ok(Self {
            root: root.canonicalize()?,
        })
    }

    pub fn run(&self, args: &[OsString]) -> Result<()> {
        let mut base = std::env::var("VMUX_CI_BASE")
            .ok()
            .filter(|base| !base.is_empty());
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
        let Some(base) = base else {
            println!("native=true");
            return Ok(());
        };
        let output = self.git(&["merge-base", "--", &base, &head])?;
        let base = String::from_utf8(output.stdout)?.trim().to_owned();
        let output = self.git(&[
            "diff",
            "--name-only",
            "--no-renames",
            "-z",
            &base,
            &head,
            "--",
        ])?;
        let paths = String::from_utf8(output.stdout)?;
        for path in paths.split_terminator('\0') {
            if self.requires_native(&base, &head, path) {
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
        if file.starts_with("docs") || crate::ci_scope::Scope::policy(file) {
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
        if file.starts_with("crates/feature/vmux_dx") {
            return true;
        }
        let Ok(before_tree) = self.git(&["ls-tree", base, "--", path]) else {
            return true;
        };
        let Ok(after_tree) = self.git(&["ls-tree", head, "--", path]) else {
            return true;
        };
        let before_mode = before_tree.stdout.get(..6);
        let after_mode = after_tree.stdout.get(..6);
        if before_mode != after_mode || !matches!(before_mode, Some(b"100644" | b"100755")) {
            return true;
        }
        let Ok(before) = self.source(base, path) else {
            return true;
        };
        let Ok(after) = self.source(head, path) else {
            return true;
        };
        if before.changed(&after) {
            return true;
        }
        let Ok(roots) = self.library_roots(file) else {
            return true;
        };
        !Modules::new(self, base, file).portable(&roots)
            || !Modules::new(self, head, file).portable(&roots)
    }

    fn library_roots(&self, file: &Path) -> Result<Vec<PathBuf>> {
        let mut command =
            Command::new(std::env::var_os("CARGO_BIN").unwrap_or_else(|| "cargo".into()));
        command
            .args(["metadata", "--locked", "--no-deps", "--format-version=1"])
            .current_dir(&self.root);
        let metadata = Execution::new(command).output(None)?;
        let mut command = Command::new("jq");
        command.args(["-j", r#".packages[] | .manifest_path as $manifest | .targets[] | select(any(.kind[]; . == "lib" or . == "proc-macro")) | $manifest, "\u0000", .src_path, "\u0000""#]);
        let output = Execution::new(command).output(Some(&metadata.stdout))?;
        let records = String::from_utf8(output.stdout)?;
        let mut fields = records.split_terminator('\0');
        let mut roots = Vec::new();
        let mut depth = 0;
        while let Some(manifest) = fields.next() {
            let source = fields.next().ok_or("Missing Cargo library source")?;
            let directory = Path::new(manifest)
                .parent()
                .ok_or("Missing Cargo package directory")?
                .strip_prefix(&self.root)?;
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
            roots.push(Path::new(source).strip_prefix(&self.root)?.to_path_buf());
        }
        if roots.is_empty() {
            return Err("Cannot establish the Rust library module roots".into());
        }
        Ok(roots)
    }

    pub(super) fn syntax(&self, revision: &str, path: &Path) -> Result<syn::File> {
        let path = path.to_str().ok_or("Invalid Rust module path")?;
        let output = self.git(&["show", &format!("{revision}:{path}")])?;
        Ok(syn::parse_file(&String::from_utf8(output.stdout)?)?)
    }

    fn source(&self, revision: &str, path: &str) -> Result<Source> {
        let output = self.git(&["show", &format!("{revision}:{path}")])?;
        Source::parse(&String::from_utf8(output.stdout)?)
    }

    pub(super) fn git(&self, args: &[&str]) -> Result<Output> {
        let mut command = Command::new("git");
        command.args(args).current_dir(&self.root);
        for name in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_COMMON_DIR",
            "GIT_OBJECT_DIRECTORY",
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
            "GIT_PREFIX",
            "GIT_CONFIG",
            "GIT_CONFIG_PARAMETERS",
            "GIT_CONFIG_COUNT",
            "GIT_SHALLOW_FILE",
        ] {
            command.env_remove(name);
        }
        Execution::new(command).output(None)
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

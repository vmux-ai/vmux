use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use git::{ChangedPaths, GitChanges, LibraryMetadata, MergeBase, RevisionText, TreeEntry};
use modules::PortableModules;
use source::Source;

use crate::Result;
use crate::ci::ci_scope::PolicyPath;
use crate::environment::EnvVar;
use crate::project_config::DxProjectConfig;

mod condition;
mod git;
mod modules;
mod source;

pub struct Changes;

impl TryFrom<(PathBuf, &[OsString])> for Changes {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((root, args): (PathBuf, &[OsString])) -> Result<Self> {
        let git = GitChanges::try_from(root)?;
        let default_base = EnvVar::from((&git.env, "VMUX_CI_BASE"))
            .0
            .and_then(OsStr::to_str)
            .filter(|base| !base.is_empty())
            .map(str::to_owned);
        let references = References::try_from((default_base, args))?;
        let Some(base) = references.base else {
            println!("native=true");
            return Ok(Self);
        };
        let base = MergeBase::try_from((&git, base.as_str(), references.head.as_str()))?.0;
        let paths = ChangedPaths::try_from((&git, base.as_str(), references.head.as_str()))?.0;
        for path in paths.split_terminator('\0') {
            if NativeRequired::from((&git, base.as_str(), references.head.as_str(), path)).0 {
                eprintln!("Native CI required by {path}");
                println!("native=true");
                return Ok(Self);
            }
        }
        eprintln!("Native CI unchanged: only portable test or documentation inputs changed");
        println!("native=false");
        Ok(Self)
    }
}

#[derive(Clone, Copy)]
struct NativeRequired(bool);

impl From<(&GitChanges, &str, &str, &str)> for NativeRequired {
    fn from((git, base, head, path): (&GitChanges, &str, &str, &str)) -> Self {
        let file = Path::new(path);
        if file.starts_with("docs") || PolicyPath::from(file).0 {
            return Self(false);
        }
        if !file.starts_with("crates") || file.extension().is_none_or(|extension| extension != "rs")
        {
            return Self(true);
        }
        if file.file_name().is_some_and(|name| name == "build.rs") {
            return Self(true);
        }
        if file.parent() == Some(Path::new("crates")) {
            return Self(true);
        }
        let dx_dir = DxProjectConfig::try_from(&git.root)
            .ok()
            .and_then(|config| config.workspace.dx_dir);
        if let Some(dx_dir) = dx_dir
            && file.starts_with(dx_dir)
        {
            return Self(true);
        }
        let Ok(before_tree) = TreeEntry::try_from((git, base, path)).map(|value| value.0) else {
            return Self(true);
        };
        let Ok(after_tree) = TreeEntry::try_from((git, head, path)).map(|value| value.0) else {
            return Self(true);
        };
        let before_mode = before_tree.get(..6);
        let after_mode = after_tree.get(..6);
        if before_mode != after_mode || !matches!(before_mode, Some(b"100644" | b"100755")) {
            return Self(true);
        }
        let Ok(before) = RevisionText::try_from((git, base, path))
            .and_then(|text| Source::try_from(text.0.as_str()))
        else {
            return Self(true);
        };
        let Ok(after) = RevisionText::try_from((git, head, path))
            .and_then(|text| Source::try_from(text.0.as_str()))
        else {
            return Self(true);
        };
        if before != after {
            return Self(true);
        }
        let Ok(records) = LibraryMetadata::try_from(git).map(|value| value.0) else {
            return Self(true);
        };
        let Ok(roots) = LibraryRoots::try_from((git.root.as_path(), records.as_str(), file)) else {
            return Self(true);
        };
        Self(
            !PortableModules::from((git, base, file, roots.0.as_slice())).0
                || !PortableModules::from((git, head, file, roots.0.as_slice())).0,
        )
    }
}

struct LibraryRoots(Vec<PathBuf>);

impl TryFrom<(&Path, &str, &Path)> for LibraryRoots {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((root, records, file): (&Path, &str, &Path)) -> Result<Self> {
        let mut fields = records.split_terminator('\0');
        let mut roots = Vec::new();
        let mut depth = 0;
        while let Some(manifest) = fields.next() {
            let source = fields.next().ok_or("Missing Cargo library source")?;
            let directory = Path::new(manifest)
                .parent()
                .ok_or("Missing Cargo package directory")?
                .strip_prefix(root)?;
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
            roots.push(Path::new(source).strip_prefix(root)?.to_path_buf());
        }
        if roots.is_empty() {
            return Err("Cannot establish the Rust library module roots".into());
        }
        Ok(Self(roots))
    }
}

struct References {
    base: Option<String>,
    head: String,
}

impl TryFrom<(Option<String>, &[OsString])> for References {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((mut base, args): (Option<String>, &[OsString])) -> Result<Self> {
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
                Source::try_from(before).unwrap() == Source::try_from(after).unwrap(),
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
                Source::try_from(before).unwrap() != Source::try_from(after).unwrap(),
                "{after}"
            );
        }
    }

    #[test]
    fn unchanged_platform_tests_do_not_rebuild_for_a_portable_test_edit() {
        let before = "#[cfg(test)] mod tests { #[cfg(target_os = \"macos\")] fn native() { same(); } fn portable() { one(); } }";
        let after = "#[cfg(test)] mod tests { #[cfg(target_os = \"macos\")] fn native() { same(); } fn portable() { two(); } }";
        assert!(Source::try_from(before).unwrap() == Source::try_from(after).unwrap());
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
                Source::try_from(before.as_str()).unwrap()
                    != Source::try_from(after.as_str()).unwrap(),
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
                Source::try_from(before.as_str()).unwrap()
                    != Source::try_from(after.as_str()).unwrap(),
                "{condition}"
            );
        }
    }
}

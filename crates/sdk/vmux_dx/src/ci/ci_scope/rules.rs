use std::path::{Component, Path};
use std::str;

use super::PolicyPath;

#[derive(Clone, Copy)]
pub(super) struct PathRule<'a>(pub(super) &'a Path);

impl From<PathRule<'_>> for bool {
    fn from(rule: PathRule<'_>) -> Self {
        let (documentation, auxiliary_workflow, _) = <(bool, bool, bool)>::from(rule);
        if documentation || PolicyPath::from(rule.0).0 || auxiliary_workflow {
            return false;
        }
        if rule.0.file_name().is_some_and(|name| name == "Cargo.lock") {
            return !rule.0.starts_with("website") && !rule.0.starts_with("examples");
        }
        if matches!(
            rule.0.to_str(),
            Some(
                "Cargo.toml"
                    | "vmux.toml"
                    | "build.rs"
                    | "rust-toolchain.toml"
                    | "tool-versions.env"
                    | ".gitattributes"
                    | ".env"
            )
        ) || rule
            .0
            .to_str()
            .is_some_and(|path| path.starts_with(".env."))
        {
            return true;
        }
        for directory in [".cargo", ".github", "scripts", "cef", "packaging"] {
            if rule.0.starts_with(directory) {
                return true;
            }
        }
        false
    }
}

impl From<PathRule<'_>> for (bool, bool, bool) {
    fn from(rule: PathRule<'_>) -> Self {
        let documentation = rule.0 == Path::new(".gitignore")
            || rule.0.starts_with("docs")
            || (!rule.0.starts_with("crates")
                && rule
                    .0
                    .extension()
                    .is_some_and(|extension| extension == "md"));
        let auxiliary_workflow = rule.0.starts_with(".github/workflows")
            && !matches!(
                rule.0.to_str(),
                Some(
                    ".github/workflows/ci.yml"
                        | ".github/workflows/nightly.yml"
                        | ".github/workflows/build-cef.yml"
                )
            );
        let mut macos_path = false;
        for component in rule.0.components() {
            let Component::Normal(part) = component else {
                continue;
            };
            let Some(name) = part.to_str() else {
                continue;
            };
            let stem = name.strip_suffix(".rs").unwrap_or(name);
            if matches!(stem, "macos" | "darwin")
                || stem.starts_with("macos_")
                || stem.ends_with("_macos")
            {
                macos_path = true;
                break;
            }
        }
        (documentation, auxiliary_workflow, macos_path)
    }
}

#[derive(Clone, Copy)]
pub(super) struct SourceBytes<'a>(pub(super) &'a [u8]);

impl From<SourceBytes<'_>> for bool {
    fn from(bytes: SourceBytes<'_>) -> Self {
        let Ok(text) = str::from_utf8(bytes.0) else {
            return false;
        };
        for needle in [
            "target_os = \"macos\"",
            "target_os=\"macos\"",
            "target_os = \"ios\"",
            "target_os=\"ios\"",
        ] {
            if text.contains(needle) {
                return true;
            }
        }
        false
    }
}

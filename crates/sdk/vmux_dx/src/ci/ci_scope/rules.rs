use std::path::{Component, Path};
use std::str;

use super::Scope;

#[derive(Clone, Copy)]
pub(super) struct PathRule<'a>(pub(super) &'a Path);

impl PathRule<'_> {
    pub(super) fn macos_path(self) -> bool {
        for component in self.0.components() {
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
                return true;
            }
        }
        false
    }

    pub(super) fn framework(self, framework_dirs: &[String]) -> bool {
        if self.0 == Path::new("crates/sdk/vmux_ecs/src/cli.rs")
            || self.0.starts_with("crates/sdk/vmux_ecs/src/cli")
        {
            return false;
        }
        for directory in framework_dirs {
            if self.0.starts_with(directory) {
                return true;
            }
        }
        false
    }

    pub(super) fn documentation(self) -> bool {
        self.0 == Path::new(".gitignore")
            || self.0.starts_with("docs")
            || (!self.0.starts_with("crates")
                && self
                    .0
                    .extension()
                    .is_some_and(|extension| extension == "md"))
    }

    pub(super) fn auxiliary_workflow(self) -> bool {
        self.0.starts_with(".github/workflows")
            && !matches!(
                self.0.to_str(),
                Some(
                    ".github/workflows/ci.yml"
                        | ".github/workflows/nightly.yml"
                        | ".github/workflows/build-cef.yml"
                )
            )
    }

    pub(super) fn global(self) -> bool {
        if self.documentation() || Scope::policy(self.0) || self.auxiliary_workflow() {
            return false;
        }
        if self.0.file_name().is_some_and(|name| name == "Cargo.lock") {
            return !self.0.starts_with("website") && !self.0.starts_with("examples");
        }
        if matches!(
            self.0.to_str(),
            Some(
                "Cargo.toml"
                    | "vmux.toml"
                    | "build.rs"
                    | "rust-toolchain.toml"
                    | "tool-versions.env"
                    | ".gitattributes"
                    | ".env"
            )
        ) || self
            .0
            .to_str()
            .is_some_and(|path| path.starts_with(".env."))
        {
            return true;
        }
        for directory in [".cargo", ".github", "scripts", "cef", "packaging"] {
            if self.0.starts_with(directory) {
                return true;
            }
        }
        false
    }
}

#[derive(Clone, Copy)]
pub(super) struct SourceBytes<'a>(pub(super) &'a [u8]);

impl SourceBytes<'_> {
    pub(super) fn mentions_macos_cfg(self) -> bool {
        let Ok(text) = str::from_utf8(self.0) else {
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

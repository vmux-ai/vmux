use std::error::Error;
use std::path::{Path, PathBuf};

use semver::Version;
use vmux_ecs::cli::{CliArgValue, CliFlag, CliInvocation};
use vmux_path::{AtomicPublication, BoundedSymlink};

use crate::Result;
use crate::fs_jobs::{ReadDir, ReadSymlinkMetadata};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionBumpEdit {
    pub relative: PathBuf,
    pub updated: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionBumpPlan {
    pub from: String,
    pub to: String,
    pub edits: Vec<VersionBumpEdit>,
}

impl TryFrom<(&Path, &str)> for VersionBumpPlan {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((root, target_version): (&Path, &str)) -> Result<Self> {
        let to = Version::parse(target_version.trim())
            .map_err(|err| format!("Invalid semver '{target_version}': {err}"))?
            .to_string();
        let root_cargo = String::try_from(BoundedSymlink(
            (root.join("Cargo.toml")).as_ref(),
            16 * 1024 * 1024,
        ))?;
        let mut from = None;
        let mut in_workspace_pkg = false;
        for line in root_cargo.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with('[') {
                in_workspace_pkg = trimmed == "[workspace.package]";
                continue;
            }
            if in_workspace_pkg
                && let Some(rest) = trimmed.strip_prefix("version")
                && let Some(val) = rest.trim().strip_prefix('=')
            {
                let unquoted = val.trim().trim_matches('"');
                if !unquoted.is_empty() {
                    from = Some(unquoted.to_string());
                    break;
                }
            }
        }
        let from = from.ok_or("Root Cargo.toml is missing [workspace.package] version")?;
        if from == to {
            return Ok(Self {
                from,
                to,
                edits: Vec::new(),
            });
        }
        let from_pin = format!("version = \"={from}\"");
        let to_pin = format!("version = \"={to}\"");
        let from_ws = format!("version = \"{from}\"");
        let to_ws = format!("version = \"{to}\"");
        let mut edits = Vec::new();
        let next_root = root_cargo
            .replace(&from_pin, &to_pin)
            .replacen(&from_ws, &to_ws, 1);
        if next_root != root_cargo {
            edits.push(VersionBumpEdit {
                relative: PathBuf::from("Cargo.toml"),
                updated: next_root,
            });
        }
        let mut cargo_paths = Vec::new();
        let mut stack = vec![root.join("patches"), root.join("crates")];
        while let Some(dir) = stack.pop() {
            let Ok(ReadDir(entries)) = ReadDir::try_from(dir) else {
                continue;
            };
            for entry in entries.into_iter().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if path.file_name().and_then(|n| n.to_str()) != Some("target") {
                        stack.push(path);
                    }
                } else if path.file_name().and_then(|n| n.to_str()) == Some("Cargo.toml")
                    && let Ok(rel) = path.strip_prefix(root)
                {
                    cargo_paths.push(rel.to_path_buf());
                }
            }
        }
        cargo_paths.sort();
        for relative in cargo_paths {
            let content = String::try_from(BoundedSymlink(
                (root.join(&relative)).as_ref(),
                16 * 1024 * 1024,
            ))?;
            let updated = content.replace(&from_pin, &to_pin);
            if updated != content {
                edits.push(VersionBumpEdit { relative, updated });
            }
        }
        let js_rel = PathBuf::from("packages/vmux-js/package.json");
        let js_path = root.join(&js_rel);
        let has_js = ReadSymlinkMetadata::try_from(js_path.clone())
            .is_ok_and(|meta| meta.0.is_file() && !meta.0.file_type().is_symlink());
        if has_js {
            let content = String::try_from(BoundedSymlink(js_path.as_ref(), 16 * 1024 * 1024))?;
            let updated = content.replacen(
                &format!("\"version\": \"{from}\""),
                &format!("\"version\": \"{to}\""),
                1,
            );
            if updated != content {
                edits.push(VersionBumpEdit {
                    relative: js_rel,
                    updated,
                });
            }
        }
        Ok(Self { from, to, edits })
    }
}

pub struct VersionBumpExecution;

impl TryFrom<(&CliInvocation, &Path)> for VersionBumpExecution {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((invocation, root): (&CliInvocation, &Path)) -> Result<Self> {
        let version = CliArgValue::from((invocation, "version"))
            .0
            .ok_or("Missing version; usage: vmux dx bump-version <semver> [--dry-run]")?;
        let dry_run = CliFlag::from((invocation, "dry-run")).0;
        let plan = VersionBumpPlan::try_from((root, version))?;
        if plan.edits.is_empty() {
            println!("Workspace already at version {}.", plan.to);
            return Ok(Self);
        }
        if !dry_run {
            for edit in &plan.edits {
                AtomicPublication::from((
                    (root.join(&edit.relative)).as_ref(),
                    edit.updated.as_bytes(),
                ))
                .result?;
            }
        }
        let mode = if dry_run { "Would update" } else { "Updated" };
        println!(
            "{mode} {} file(s) from {} to {}:",
            plan.edits.len(),
            plan.from,
            plan.to
        );
        for edit in &plan.edits {
            println!("  {}", edit.relative.display());
        }
        Ok(Self)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn version_bump_plan_rewrites_workspace_pins_and_js_package_json() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("crates/sdk/vmux_sdk")).unwrap();
        fs::create_dir_all(root.join("packages/vmux-js")).unwrap();
        fs::write(
            root.join("Cargo.toml"),
            "[workspace.package]\nversion = \"0.0.35\"\n[workspace.dependencies]\nbevy_cef = { version = \"=0.0.35\" }\n",
        )
        .unwrap();
        fs::write(
            root.join("crates/sdk/vmux_sdk/Cargo.toml"),
            "[dependencies]\nvmux_ecs = { version = \"=0.0.35\", path = \"../vmux_ecs\" }\n",
        )
        .unwrap();
        fs::write(
            root.join("packages/vmux-js/package.json"),
            "{\n  \"name\": \"@vmux/sdk\",\n  \"version\": \"0.0.35\"\n}\n",
        )
        .unwrap();

        let plan = VersionBumpPlan::try_from((root, "0.1.0")).unwrap();
        assert_eq!(plan.from, "0.0.35");
        assert_eq!(plan.to, "0.1.0");
        assert_eq!(plan.edits.len(), 3);
        for edit in &plan.edits {
            AtomicPublication::from((
                (root.join(&edit.relative)).as_ref(),
                edit.updated.as_bytes(),
            ))
            .result
            .unwrap();
        }

        assert!(
            fs::read_to_string(root.join("Cargo.toml"))
                .unwrap()
                .contains("version = \"0.1.0\"")
        );
        assert!(
            fs::read_to_string(root.join("crates/sdk/vmux_sdk/Cargo.toml"))
                .unwrap()
                .contains("version = \"=0.1.0\"")
        );
        assert!(
            fs::read_to_string(root.join("packages/vmux-js/package.json"))
                .unwrap()
                .contains("\"version\": \"0.1.0\"")
        );
        assert!(VersionBumpPlan::try_from((root, "not-semver")).is_err());
    }
}

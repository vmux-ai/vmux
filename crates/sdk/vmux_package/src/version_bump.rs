use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use semver::Version;
use vmux_ecs::cli::{CliInvocation, CliOutcome};

use crate::Result;
use vmux_dx::Stage;
use vmux_dx::fs_jobs::{ReadDir, ReadSymlinkMetadata};

pub struct VersionBumpPlugin;

impl Plugin for VersionBumpPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, handle_bump_version.before(Stage::Initialize));
    }
}

fn handle_bump_version(
    requests: Query<(Entity, &CliInvocation), Without<CliOutcome>>,
    mut commands: Commands,
) {
    for (entity, invocation) in &requests {
        if !(invocation.command == "dx.checks.bump-version") {
            continue;
        }
        let root = vmux_ecs::cli::CliArgOsValue::from((invocation, "root"))
            .0
            .map(PathBuf::from)
            .map_or_else(std::env::current_dir, Ok);
        let result = match root {
            Ok(root) => VersionBumpPlan::execute_invocation(invocation, &root),
            Err(error) => Err(error.into()),
        };
        let outcome = match result {
            Ok(()) => Ok(0),
            Err(error) => Err(error.to_string()),
        };
        commands.entity(entity).insert(CliOutcome(outcome));
    }
}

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

impl VersionBumpPlan {
    pub fn build(root: &Path, target_version: &str) -> Result<Self> {
        let to = Version::parse(target_version.trim())
            .map_err(|err| format!("Invalid semver '{target_version}': {err}"))?
            .to_string();
        let root_cargo = vmux_path::BoundedFile::read_following_symlinks_to_string(
            root.join("Cargo.toml"),
            16 * 1024 * 1024,
        )?;
        let from = VersionRewriter::extract_workspace_version(&root_cargo)
            .ok_or("Root Cargo.toml is missing [workspace.package] version")?;
        if from == to {
            return Ok(Self {
                from,
                to,
                edits: Vec::new(),
            });
        }
        let rewriter = VersionRewriter {
            from: &from,
            to: &to,
        };
        let mut edits = Vec::new();
        let next_root = rewriter.rewrite_cargo_toml(&root_cargo, true);
        if next_root != root_cargo {
            edits.push(VersionBumpEdit {
                relative: PathBuf::from("Cargo.toml"),
                updated: next_root,
            });
        }
        let mut cargo_paths = Vec::new();
        for dir in ["crates", "patches"] {
            VersionRewriter::collect_cargo_manifests(&root.join(dir), root, &mut cargo_paths);
        }
        cargo_paths.sort();
        for relative in cargo_paths {
            let content = vmux_path::BoundedFile::read_following_symlinks_to_string(
                root.join(&relative),
                16 * 1024 * 1024,
            )?;
            let updated = rewriter.rewrite_cargo_toml(&content, false);
            if updated != content {
                edits.push(VersionBumpEdit { relative, updated });
            }
        }
        let js_rel = PathBuf::from("packages/vmux-js/package.json");
        let js_path = root.join(&js_rel);
        let has_js = ReadSymlinkMetadata::try_from(js_path.clone())
            .is_ok_and(|meta| meta.0.is_file() && !meta.0.file_type().is_symlink());
        if has_js {
            let content = vmux_path::BoundedFile::read_following_symlinks_to_string(
                &js_path,
                16 * 1024 * 1024,
            )?;
            let updated = rewriter.rewrite_package_json(&content);
            if updated != content {
                edits.push(VersionBumpEdit {
                    relative: js_rel,
                    updated,
                });
            }
        }
        Ok(Self { from, to, edits })
    }

    pub fn apply(&self, root: &Path) -> Result<()> {
        for edit in &self.edits {
            vmux_path::AtomicFile::write(root.join(&edit.relative), edit.updated.as_bytes())?;
        }
        Ok(())
    }

    pub fn execute_invocation(invocation: &CliInvocation, root: &Path) -> Result<()> {
        let version = vmux_ecs::cli::CliArgValue::from((invocation, "version"))
            .0
            .ok_or("Missing version; usage: vmux dx bump-version <semver> [--dry-run]")?;
        let dry_run = vmux_ecs::cli::CliFlag::from((invocation, "dry-run")).0;
        let plan = Self::build(root, version)?;
        if plan.edits.is_empty() {
            println!("Workspace already at version {}.", plan.to);
            return Ok(());
        }
        if !dry_run {
            plan.apply(root)?;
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
        Ok(())
    }
}

struct VersionRewriter<'a> {
    from: &'a str,
    to: &'a str,
}

impl VersionRewriter<'_> {
    fn extract_workspace_version(cargo_toml: &str) -> Option<String> {
        let mut in_workspace_pkg = false;
        for line in cargo_toml.lines() {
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
                    return Some(unquoted.to_string());
                }
            }
        }
        None
    }

    fn rewrite_cargo_toml(&self, content: &str, is_root: bool) -> String {
        let from_pin = format!("version = \"={}\"", self.from);
        let to_pin = format!("version = \"={}\"", self.to);
        let mut out = content.replace(&from_pin, &to_pin);
        if is_root {
            let from_ws = format!("version = \"{}\"", self.from);
            let to_ws = format!("version = \"{}\"", self.to);
            out = out.replacen(&from_ws, &to_ws, 1);
        }
        out
    }

    fn rewrite_package_json(&self, content: &str) -> String {
        let from_field = format!("\"version\": \"{}\"", self.from);
        let to_field = format!("\"version\": \"{}\"", self.to);
        content.replacen(&from_field, &to_field, 1)
    }

    fn collect_cargo_manifests(dir: &Path, root: &Path, out: &mut Vec<PathBuf>) {
        let Ok(ReadDir(entries)) = ReadDir::try_from(dir.to_path_buf()) else {
            return;
        };
        for entry in entries.into_iter().flatten() {
            let path = entry.path();
            if path.is_dir() {
                if path.file_name().and_then(|n| n.to_str()) == Some("target") {
                    continue;
                }
                Self::collect_cargo_manifests(&path, root, out);
            } else if path.file_name().and_then(|n| n.to_str()) == Some("Cargo.toml")
                && let Ok(rel) = path.strip_prefix(root)
            {
                out.push(rel.to_path_buf());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_bump_plan_rewrites_workspace_pins_and_js_package_json() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("crates/sdk/vmux_sdk")).unwrap();
        std::fs::create_dir_all(root.join("packages/vmux-js")).unwrap();
        std::fs::write(
            root.join("Cargo.toml"),
            "[workspace.package]\nversion = \"0.0.35\"\n[workspace.dependencies]\nbevy_cef = { version = \"=0.0.35\" }\n",
        )
        .unwrap();
        std::fs::write(
            root.join("crates/sdk/vmux_sdk/Cargo.toml"),
            "[dependencies]\nvmux_ecs = { version = \"=0.0.35\", path = \"../vmux_ecs\" }\n",
        )
        .unwrap();
        std::fs::write(
            root.join("packages/vmux-js/package.json"),
            "{\n  \"name\": \"@vmux/sdk\",\n  \"version\": \"0.0.35\"\n}\n",
        )
        .unwrap();

        let plan = VersionBumpPlan::build(root, "0.1.0").unwrap();
        assert_eq!(plan.from, "0.0.35");
        assert_eq!(plan.to, "0.1.0");
        assert_eq!(plan.edits.len(), 3);
        plan.apply(root).unwrap();

        assert!(
            std::fs::read_to_string(root.join("Cargo.toml"))
                .unwrap()
                .contains("version = \"0.1.0\"")
        );
        assert!(
            std::fs::read_to_string(root.join("crates/sdk/vmux_sdk/Cargo.toml"))
                .unwrap()
                .contains("version = \"=0.1.0\"")
        );
        assert!(
            std::fs::read_to_string(root.join("packages/vmux-js/package.json"))
                .unwrap()
                .contains("\"version\": \"0.1.0\"")
        );
        assert!(VersionBumpPlan::build(root, "not-semver").is_err());
    }
}

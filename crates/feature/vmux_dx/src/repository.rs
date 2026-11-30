use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use bevy_ecs::prelude::*;

use crate::Result;

#[derive(Component, Clone, Debug)]
pub struct Checkout {
    pub root: PathBuf,
    pub target: PathBuf,
    pub build_target: Option<OsString>,
}

impl Checkout {
    pub fn title(&self, profile: &str, product: &str) -> Result<String> {
        if profile == "release" {
            return Ok(product.into());
        }
        let mut source = String::new();
        for arguments in [
            ["symbolic-ref", "--quiet", "--short", "HEAD"].as_slice(),
            ["rev-parse", "--short=7", "HEAD"].as_slice(),
        ] {
            let mut command = crate::environment::Environment::current().command("git", &self.root);
            command.args(arguments);
            let output = command.output()?;
            if output.status.success() {
                source = std::str::from_utf8(&output.stdout)?.trim().to_owned();
                if !source.is_empty() {
                    break;
                }
            }
        }
        if source.is_empty() {
            source = "unknown".into();
        }
        Ok(match profile {
            "dev" => format!("{product} Dev ({source})"),
            "local" => format!("{product} ({source})"),
            other => format!("{product} ({other})"),
        })
    }

    pub fn directory(&self, profile: &str) -> PathBuf {
        let mut path = self.target.clone();
        if let Some(target) = &self.build_target {
            path.push(target);
        }
        path.join(profile)
    }

    pub fn configure(
        &mut self,
        target: Option<&OsStr>,
        build_target: Option<&OsStr>,
    ) -> Result<()> {
        let target = target
            .filter(|value| !value.is_empty())
            .unwrap_or(OsStr::new("target"));
        let path = if Path::new(target).is_absolute() {
            PathBuf::from(target)
        } else {
            self.root.join(target)
        };
        let path = std::path::absolute(path)?;
        let parent = path.parent().ok_or("Missing target parent")?;
        crate::driver::fs::DxFsIo::create_dir_all(parent)?;
        let path = parent
            .canonicalize()?
            .join(path.file_name().ok_or("Missing target name")?);
        if path == self.root || self.root.starts_with(&path) {
            return Err("Cargo target overlaps the source repository".into());
        }
        self.target = path;
        self.build_target = build_target
            .filter(|value| !value.is_empty())
            .map(OsStr::to_owned);
        Ok(())
    }

    pub fn tools_root(&self, environment: &crate::environment::Environment) -> PathBuf {
        if environment.get("CI") == Some(OsStr::new("true")) {
            return self.root.clone();
        }
        let dot_git = self.root.join(".git");
        if !crate::driver::fs::DxFsIo::is_regular_non_symlink_file(&dot_git) {
            return self.root.clone();
        }
        let Ok(text) = crate::driver::fs::DxFsIo::read_to_string(&dot_git) else {
            return self.root.clone();
        };
        let Some(gitdir) = text.trim().strip_prefix("gitdir:").map(str::trim) else {
            return self.root.clone();
        };
        let gitdir = if Path::new(gitdir).is_absolute() {
            PathBuf::from(gitdir)
        } else {
            self.root.join(gitdir)
        };
        let Ok(gitdir) = gitdir.canonicalize() else {
            return self.root.clone();
        };
        let commondir_file = gitdir.join("commondir");
        if !crate::driver::fs::DxFsIo::is_regular_non_symlink_file(&commondir_file) {
            return self.root.clone();
        }
        let Ok(commondir) = crate::driver::fs::DxFsIo::read_to_string(&commondir_file) else {
            return self.root.clone();
        };
        let commondir = commondir.trim();
        let common = if Path::new(commondir).is_absolute() {
            PathBuf::from(commondir)
        } else {
            gitdir.join(commondir)
        };
        let Ok(common) = common.canonicalize() else {
            return self.root.clone();
        };
        let Some(primary) = Self::primary_root(&common) else {
            return self.root.clone();
        };
        if primary.join("Cargo.toml").is_file()
            || primary.join("crates/app/vmux_cli/Cargo.toml").is_file()
        {
            primary
        } else {
            self.root.clone()
        }
    }

    fn primary_root(common: &Path) -> Option<PathBuf> {
        if common.file_name() == Some(OsStr::new(".git")) {
            let parent = common.parent()?;
            return crate::driver::fs::DxFsIo::canonical_non_symlink_dir(parent);
        }
        for name in ["config.worktree", "config"] {
            let Ok(text) = crate::driver::fs::DxFsIo::read_to_string(&common.join(name)) else {
                continue;
            };
            let mut in_core = false;
            for line in text.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with('[') && trimmed.ends_with(']') {
                    let section = trimmed[1..trimmed.len() - 1].trim();
                    in_core = section.eq_ignore_ascii_case("core");
                    continue;
                }
                if !in_core {
                    continue;
                }
                let Some((key, value)) = trimmed.split_once('=') else {
                    continue;
                };
                if !key.trim().eq_ignore_ascii_case("worktree") {
                    continue;
                }
                let value = value.trim().trim_matches('"');
                if value.is_empty() {
                    continue;
                }
                let candidate = if Path::new(value).is_absolute() {
                    PathBuf::from(value)
                } else {
                    common.join(value)
                };
                if let Some(canonical) =
                    crate::driver::fs::DxFsIo::canonical_non_symlink_dir(&candidate)
                {
                    return Some(canonical);
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests;

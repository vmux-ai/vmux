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

pub struct CheckoutOps<'a>(pub &'a Checkout);

impl CheckoutOps<'_> {
    pub fn title(&self, profile: &str, product: &str) -> Result<String> {
        if profile == "release" {
            return Ok(product.into());
        }
        let mut source = String::new();
        for arguments in [
            ["symbolic-ref", "--quiet", "--short", "HEAD"].as_slice(),
            ["rev-parse", "--short=7", "HEAD"].as_slice(),
        ] {
            let mut command =
                crate::environment::Environment::current().command("git", &self.0.root);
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
        let mut path = self.0.target.clone();
        if let Some(target) = &self.0.build_target {
            path.push(target);
        }
        path.join(profile)
    }

    pub fn tools_root(&self, environment: &crate::environment::Environment) -> PathBuf {
        if environment.get("CI") == Some(OsStr::new("true")) {
            return self.0.root.clone();
        }
        let primary = vmux_path::GitCheckoutRoot::primary_for_checkout(&self.0.root);
        if primary.join("Cargo.toml").is_file() || primary.join("vmux.toml").is_file() {
            primary
        } else {
            self.0.root.clone()
        }
    }
}

pub struct ConfiguredTarget {
    pub target: PathBuf,
    pub build_target: Option<OsString>,
}

impl TryFrom<(&Path, Option<&OsStr>, Option<&OsStr>)> for ConfiguredTarget {
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn try_from(
        (root, target, build_target): (&Path, Option<&OsStr>, Option<&OsStr>),
    ) -> Result<Self> {
        let target = target
            .filter(|value| !value.is_empty())
            .unwrap_or(OsStr::new("target"));
        let path = if Path::new(target).is_absolute() {
            PathBuf::from(target)
        } else {
            root.join(target)
        };
        let path = std::path::absolute(path)?;
        let parent = path.parent().ok_or("Missing target parent")?;
        crate::driver::fs::DxFsIo::create_dir_all(parent)?;
        let path = parent
            .canonicalize()?
            .join(path.file_name().ok_or("Missing target name")?);
        if path == root || root.starts_with(&path) {
            return Err("Cargo target overlaps the source repository".into());
        }
        Ok(Self {
            target: path,
            build_target: build_target
                .filter(|value| !value.is_empty())
                .map(OsStr::to_owned),
        })
    }
}

#[cfg(test)]
mod tests;

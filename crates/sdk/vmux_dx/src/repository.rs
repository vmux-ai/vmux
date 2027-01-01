use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::path::{self, Path, PathBuf};
use std::process::{Command, Output};
use std::result;
use std::str;

use bevy_ecs::prelude::*;
use vmux_job::CancelToken;

use crate::Result;
use crate::environment::{CommandSpec, EnvVar, Environment};
use crate::execution::Execution;
use crate::fs_jobs::CreateDirAll;

#[derive(Component, Clone, Debug)]
pub struct Checkout {
    pub root: PathBuf,
    pub target: PathBuf,
    pub build_target: Option<OsString>,
}

pub struct CheckoutTitle(pub String);

impl TryFrom<(&Checkout, &str, &str)> for CheckoutTitle {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((checkout, profile, product): (&Checkout, &str, &str)) -> Result<Self> {
        if profile == "release" {
            return Ok(Self(product.into()));
        }
        let mut source = String::new();
        for arguments in [
            ["symbolic-ref", "--quiet", "--short", "HEAD"].as_slice(),
            ["rev-parse", "--short=7", "HEAD"].as_slice(),
        ] {
            let mut command =
                Command::from(CommandSpec(&Environment::default(), "git", &checkout.root));
            command.args(arguments);
            let output = command.output()?;
            if output.status.success() {
                source = str::from_utf8(&output.stdout)?.trim().to_owned();
                if !source.is_empty() {
                    break;
                }
            }
        }
        if source.is_empty() {
            source = "unknown".into();
        }
        Ok(Self(match profile {
            "dev" => format!("{product} Dev ({source})"),
            "local" => format!("{product} ({source})"),
            other => format!("{product} ({other})"),
        }))
    }
}

pub struct CheckoutDirectory(pub PathBuf);

impl From<(&Checkout, &str)> for CheckoutDirectory {
    fn from((checkout, profile): (&Checkout, &str)) -> Self {
        let mut path = checkout.target.clone();
        if let Some(target) = &checkout.build_target {
            path.push(target);
        }
        Self(path.join(profile))
    }
}

pub struct CheckoutToolsRoot(pub PathBuf);

impl From<(&Checkout, &Environment)> for CheckoutToolsRoot {
    fn from((checkout, environment): (&Checkout, &Environment)) -> Self {
        if EnvVar::from((&environment, "CI")).0 == Some(OsStr::new("true")) {
            return Self(checkout.root.clone());
        }
        let primary = vmux_path::GitCheckoutRoot::primary_for_checkout(&checkout.root);
        Self(
            if primary.join("Cargo.toml").is_file() || primary.join("vmux.toml").is_file() {
                primary
            } else {
                checkout.root.clone()
            },
        )
    }
}

pub struct ConfiguredTarget {
    pub target: PathBuf,
    pub build_target: Option<OsString>,
}

impl TryFrom<(&Path, Option<&OsStr>, Option<&OsStr>)> for ConfiguredTarget {
    type Error = Box<dyn Error + Send + Sync>;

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
        let path = path::absolute(path)?;
        let parent = path.parent().ok_or("Missing target parent")?;
        CreateDirAll::try_from(parent.to_path_buf())?;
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

#[derive(Component, Clone)]
#[component(immutable)]
pub struct Read {
    pub root: PathBuf,
    pub arguments: Vec<&'static str>,
}

pub(crate) struct ReadOutput(pub(crate) Output);

impl TryFrom<(Read, CancelToken)> for ReadOutput {
    type Error = String;

    fn try_from((job, cancel): (Read, CancelToken)) -> result::Result<Self, String> {
        let mut command = Command::from(CommandSpec(&Environment::default(), "git", &job.root));
        command.args(job.arguments);
        let output = Output::try_from(Execution::from((command, &cancel, false)))
            .map_err(|error| error.to_string())?;
        if output.stdout.len() > 1024 * 1024 || output.stderr.len() > 1024 * 1024 {
            return Err("Git repository metadata exceeds 1 MiB".into());
        }
        Ok(Self(output))
    }
}

#[cfg(test)]
mod tests;

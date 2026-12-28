use std::error::Error;
use std::fmt;
use std::path::PathBuf;

use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_ecs::cli::{CliArgValue, CliFlag, CliInvocation};

use super::AppProfile;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct ScaffoldTarget;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    App,
    SdkCrate,
    FeatureCrate,
    Plugin,
}

impl fmt::Display for TargetKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::App => "app",
            Self::SdkCrate => "sdk_crate",
            Self::FeatureCrate => "feature_crate",
            Self::Plugin => "plugin",
        };
        formatter.write_str(label)
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct TargetName(pub String);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct TargetDir(pub PathBuf);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneratedFile {
    pub relative: PathBuf,
    pub contents: String,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct GeneratedFiles(pub Vec<GeneratedFile>);

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkspaceMemberHint(pub Option<String>);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct ScaffoldSpec {
    pub kind: TargetKind,
    pub name: String,
    pub dir: PathBuf,
    pub profile: AppProfile,
    pub force: bool,
    pub json: bool,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct ScaffoldParsed;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct ScaffoldPlanned;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct ScaffoldDirsReady;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct ScaffoldWritten;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct ScaffoldFailure(pub ScaffoldError);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct ScaffoldReportOutput(pub String);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScaffoldJsonReport {
    pub kind: TargetKind,
    pub name: String,
    pub target_dir: String,
    pub files: Vec<String>,
    pub workspace_member: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScaffoldError {
    MissingName,
    MissingCrateKind,
    ConflictingCrateKind,
    ConflictingAppProfile,
    InvalidAppProfile(String),
    InvalidAppName(String),
    InvalidCrateName(String),
    InvalidPluginName(String),
    TargetAlreadyExists(PathBuf),
    Io { path: PathBuf, detail: String },
}

impl fmt::Display for ScaffoldError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingName => formatter.write_str("Missing scaffold target name"),
            Self::MissingCrateKind => {
                formatter.write_str("Specify either --sdk or --feature for `vmux new crate`")
            }
            Self::ConflictingCrateKind => {
                formatter.write_str("Cannot pass both --sdk and --feature to `vmux new crate`")
            }
            Self::ConflictingAppProfile => formatter.write_str(
                "Specify at most one profile flag (--profile, --desktop, --web, --tui, --headless) for `vmux new app`",
            ),
            Self::InvalidAppProfile(profile) => write!(
                formatter,
                "Invalid app profile `{profile}`: expected desktop, web, tui, or headless"
            ),
            Self::InvalidAppName(name) => write!(
                formatter,
                "Invalid app name `{name}`: use lowercase snake_case or kebab-case starting with an ASCII letter"
            ),
            Self::InvalidCrateName(name) => write!(
                formatter,
                "Invalid workspace crate name `{name}`: must use strict 2-word `vmux_<noun>` format"
            ),
            Self::InvalidPluginName(name) => write!(
                formatter,
                "Invalid plugin name `{name}`: use a lowercase snake_case Rust module identifier"
            ),
            Self::TargetAlreadyExists(path) => {
                write!(
                    formatter,
                    "Scaffold target already exists: {}",
                    path.display()
                )
            }
            Self::Io { path, detail } => {
                write!(formatter, "Failed to write {}: {detail}", path.display())
            }
        }
    }
}

impl Error for ScaffoldError {}

pub(super) struct RenderedScaffoldReport(pub(super) String);

impl From<&ScaffoldJsonReport> for RenderedScaffoldReport {
    fn from(report: &ScaffoldJsonReport) -> Self {
        let mut lines = Vec::with_capacity(report.files.len() + 3);
        lines.push(format!(
            "Created {} `{}` in {}",
            report.kind, report.name, report.target_dir
        ));
        for file in &report.files {
            lines.push(format!("  {file}"));
        }
        if let Some(member) = &report.workspace_member {
            lines.push(format!(
                "Add to workspace Cargo.toml [workspace.members]: \"{member}\","
            ));
        }
        Self(lines.join("\n"))
    }
}

impl TryFrom<&CliInvocation> for AppProfile {
    type Error = ScaffoldError;

    fn try_from(invocation: &CliInvocation) -> Result<Self, Self::Error> {
        let mut selected = Vec::new();
        if let Some(raw) = CliArgValue::from((invocation, "profile")).0 {
            let parsed = Self::try_from(raw)
                .map_err(|_| ScaffoldError::InvalidAppProfile(raw.to_owned()))?;
            selected.push(parsed);
        }
        for (flag, profile) in [
            ("desktop", Self::Desktop),
            ("web", Self::Web),
            ("tui", Self::Tui),
            ("headless", Self::Headless),
        ] {
            if CliFlag::from((invocation, flag)).0 {
                selected.push(profile);
            }
        }
        match selected.as_slice() {
            [] => Ok(Self::Desktop),
            [only] => Ok(*only),
            _ => Err(ScaffoldError::ConflictingAppProfile),
        }
    }
}

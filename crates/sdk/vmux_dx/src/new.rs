use std::fmt;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_ecs::cli::{CliArgOsValue, CliArgValue, CliFlag, CliInvocation, CliOutcome};

use crate::Stage;

pub use app::{
    AppProfile, AppScaffoldError, AppScaffoldFailure, AppScaffoldOutcome, AppScaffoldSpec,
    PlannedAppFiles, ScaffoldResult, ScaffoldedFile,
};

pub mod app;
mod execute;
mod templates;
#[cfg(test)]
mod tests;

pub struct ScaffoldPlugin;

impl Plugin for ScaffoldPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            templates::PlanPlugin,
            execute::ExecutePlugin,
            app::AppSpecPlugin,
        ))
        .configure_sets(
            Update,
            (
                ScaffoldSet::Parse,
                ScaffoldSet::Plan,
                ScaffoldSet::Write,
                ScaffoldSet::Report,
            )
                .chain()
                .before(Stage::Initialize),
        )
        .add_systems(Update, parse.in_set(ScaffoldSet::Parse))
        .add_systems(Update, report.in_set(ScaffoldSet::Report));
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum ScaffoldSet {
    Parse,
    Plan,
    Write,
    Report,
}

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

impl std::error::Error for ScaffoldError {}

struct RenderedScaffoldReport(String);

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

fn parse(
    requests: Query<(Entity, &CliInvocation), (Without<ScaffoldParsed>, Without<CliOutcome>)>,
    mut commands: Commands,
) {
    for (entity, invocation) in &requests {
        let kind = match invocation.command.as_str() {
            "dx.new.app" => TargetKind::App,
            "dx.new.crate" => {
                let sdk = CliFlag::from((invocation, "sdk")).0;
                let feature = CliFlag::from((invocation, "feature")).0;
                match (sdk, feature) {
                    (true, true) => {
                        let error = ScaffoldError::ConflictingCrateKind;
                        let message = error.to_string();
                        commands.entity(entity).insert((
                            ScaffoldParsed,
                            ScaffoldFailure(error),
                            CliOutcome(Err(message)),
                        ));
                        continue;
                    }
                    (false, false) => {
                        let error = ScaffoldError::MissingCrateKind;
                        let message = error.to_string();
                        commands.entity(entity).insert((
                            ScaffoldParsed,
                            ScaffoldFailure(error),
                            CliOutcome(Err(message)),
                        ));
                        continue;
                    }
                    (true, false) => TargetKind::SdkCrate,
                    (false, true) => TargetKind::FeatureCrate,
                }
            }
            "dx.new.plugin" => TargetKind::Plugin,
            _ => continue,
        };
        let Some(name) = CliArgValue::from((invocation, "name")).0 else {
            let error = ScaffoldError::MissingName;
            let message = error.to_string();
            commands.entity(entity).insert((
                ScaffoldParsed,
                ScaffoldFailure(error),
                CliOutcome(Err(message)),
            ));
            continue;
        };
        let dir = match CliArgOsValue::from((invocation, "dir"))
            .0
            .map(PathBuf::from)
            .map_or_else(std::env::current_dir, Ok)
        {
            Ok(dir) => dir,
            Err(error) => {
                let failure = ScaffoldError::Io {
                    path: PathBuf::from("."),
                    detail: error.to_string(),
                };
                let message = failure.to_string();
                commands.entity(entity).insert((
                    ScaffoldParsed,
                    ScaffoldFailure(failure),
                    CliOutcome(Err(message)),
                ));
                continue;
            }
        };
        let profile = if kind == TargetKind::App {
            match AppProfile::try_from(invocation) {
                Ok(profile) => profile,
                Err(error) => {
                    let message = error.to_string();
                    commands.entity(entity).insert((
                        ScaffoldParsed,
                        ScaffoldFailure(error),
                        CliOutcome(Err(message)),
                    ));
                    continue;
                }
            }
        } else {
            AppProfile::Desktop
        };
        let force = CliFlag::from((invocation, "force")).0;
        let json = CliFlag::from((invocation, "json")).0;
        commands.entity(entity).insert((
            ScaffoldParsed,
            ScaffoldSpec {
                kind,
                name: name.to_owned(),
                dir,
                profile,
                force,
                json,
            },
        ));
    }
}

fn report(
    requests: Query<(Entity, &ScaffoldSpec), (With<ScaffoldWritten>, Without<CliOutcome>)>,
    targets: Query<
        (
            &ChildOf,
            &TargetKind,
            &TargetName,
            &TargetDir,
            &GeneratedFiles,
            &WorkspaceMemberHint,
        ),
        With<ScaffoldTarget>,
    >,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        let Some((_, kind, name, dir, files, member)) = targets
            .iter()
            .find(|(parent, _, _, _, _, _)| parent.parent() == entity)
        else {
            continue;
        };
        let relative_files: Vec<String> = files
            .0
            .iter()
            .map(|file| file.relative.to_string_lossy().replace('\\', "/"))
            .collect();
        let payload = ScaffoldJsonReport {
            kind: *kind,
            name: name.0.clone(),
            target_dir: dir.0.display().to_string(),
            files: relative_files,
            workspace_member: member.0.clone(),
        };
        let rendered = if request.json {
            match serde_json::to_string_pretty(&payload) {
                Ok(text) => text,
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(CliOutcome(Err(error.to_string())));
                    continue;
                }
            }
        } else {
            RenderedScaffoldReport::from(&payload).0
        };
        println!("{rendered}");
        commands
            .entity(entity)
            .insert((ScaffoldReportOutput(rendered), CliOutcome(Ok(0))));
    }
}

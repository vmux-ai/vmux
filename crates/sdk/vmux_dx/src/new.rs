use std::env;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::{CliArgOsValue, CliArgValue, CliFlag, CliInvocation, CliOutcome};
use vmux_path::AtomicPublication;

use crate::Stage;
use crate::fs_jobs::CreateDirAll;

pub use app::{
    AppProfile, AppScaffoldError, AppScaffoldFailure, AppScaffoldOutcome, AppScaffoldSpec,
    PlannedAppFiles, ScaffoldResult, ScaffoldedFile,
};
use model::RenderedScaffoldReport;
pub use model::{
    GeneratedFile, GeneratedFiles, ScaffoldDirsReady, ScaffoldError, ScaffoldFailure,
    ScaffoldJsonReport, ScaffoldParsed, ScaffoldPlanned, ScaffoldReportOutput, ScaffoldSpec,
    ScaffoldTarget, ScaffoldWritten, TargetDir, TargetKind, TargetName, WorkspaceMemberHint,
};

pub mod app;
mod model;
mod templates;
#[cfg(test)]
mod tests;

pub struct ScaffoldPlugin;

impl Plugin for ScaffoldPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(templates::PlanPlugin)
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
            .add_systems(
                Update,
                ((prepare_dirs, write_files).chain(), write_spec).in_set(ScaffoldSet::Write),
            )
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
            .map_or_else(env::current_dir, Ok)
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

fn prepare_dirs(
    requests: Query<
        Entity,
        (
            With<ScaffoldSpec>,
            With<ScaffoldPlanned>,
            Without<ScaffoldDirsReady>,
            Without<CliOutcome>,
        ),
    >,
    targets: Query<(&ChildOf, &TargetDir, &GeneratedFiles), With<ScaffoldTarget>>,
    mut commands: Commands,
) {
    for entity in &requests {
        let Some((_, target_dir, files)) = targets
            .iter()
            .find(|(parent, _, _)| parent.parent() == entity)
        else {
            continue;
        };
        let mut failed = CreateDirAll::try_from(target_dir.0.clone())
            .err()
            .map(|error| ScaffoldError::Io {
                path: target_dir.0.clone(),
                detail: error.to_string(),
            });
        if failed.is_none() {
            for file in &files.0 {
                let destination = target_dir.0.join(&file.relative);
                if let Some(parent) = destination.parent()
                    && let Err(error) = CreateDirAll::try_from(parent.to_path_buf())
                {
                    failed = Some(ScaffoldError::Io {
                        path: parent.to_path_buf(),
                        detail: error.to_string(),
                    });
                    break;
                }
            }
        }
        if let Some(failure) = failed {
            let message = failure.to_string();
            commands
                .entity(entity)
                .insert((ScaffoldFailure(failure), CliOutcome(Err(message))));
        } else {
            commands.entity(entity).insert(ScaffoldDirsReady);
        }
    }
}

fn write_files(
    requests: Query<
        Entity,
        (
            With<ScaffoldSpec>,
            With<ScaffoldDirsReady>,
            Without<ScaffoldWritten>,
            Without<CliOutcome>,
        ),
    >,
    targets: Query<(&ChildOf, &TargetDir, &GeneratedFiles), With<ScaffoldTarget>>,
    mut commands: Commands,
) {
    for entity in &requests {
        let Some((_, target_dir, files)) = targets
            .iter()
            .find(|(parent, _, _)| parent.parent() == entity)
        else {
            continue;
        };
        let mut failed = None;
        for file in &files.0 {
            let destination = target_dir.0.join(&file.relative);
            if let Err(error) =
                AtomicPublication::from((destination.as_ref(), file.contents.as_bytes())).result
            {
                failed = Some(ScaffoldError::Io {
                    path: destination,
                    detail: error.to_string(),
                });
                break;
            }
        }
        if let Some(failure) = failed {
            let message = failure.to_string();
            commands
                .entity(entity)
                .insert((ScaffoldFailure(failure), CliOutcome(Err(message))));
        } else {
            commands.entity(entity).insert(ScaffoldWritten);
        }
    }
}

fn write_spec(
    specs: Query<
        (Entity, &AppScaffoldSpec),
        (Without<AppScaffoldOutcome>, Without<AppScaffoldFailure>),
    >,
    mut commands: Commands,
) {
    for (entity, spec) in &specs {
        match ScaffoldResult::try_from(spec) {
            Ok(result) => {
                commands.entity(entity).insert(AppScaffoldOutcome(result));
            }
            Err(error) => {
                commands.entity(entity).insert(AppScaffoldFailure(error));
            }
        }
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

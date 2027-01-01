use super::DecideStep;
use super::Failed;
use super::IoRequest;
use super::queries::Facts;
use super::requests::Run;
use super::requests::RunPhase;
use super::state::CommitSlot;
use super::state::DirectorySlot;
use super::state::EntriesSlot;
use super::state::PathSlot;
use super::state::Target;
use crate::debug::jobs::CaptureOutput;
use crate::debug::jobs::InspectPath;
use crate::debug::jobs::PathMetadata;
use crate::debug::jobs::ReadDirectory;
use crate::debug::jobs::RunProcess;
use crate::debug::jobs::SpawnProcess;
use crate::environment::EnvVar;
use crate::execution::Failure;
use crate::product::ProductMetadata;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::ffi::OsStr;
use std::ffi::OsString;
use vmux_ecs::JobWake;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum ProbePhase {
    Frontend,
    Desktop,
}

pub(super) struct ProbePlugin;

impl bevy_app::Plugin for ProbePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (ProbePhase::Frontend, ProbePhase::Desktop)
                .chain()
                .in_set(DecideStep::Probe),
        )
        .add_systems(
            Update,
            (prepare_frontend, serve)
                .chain()
                .in_set(ProbePhase::Frontend),
        )
        .add_systems(
            Update,
            (run_start_binary, run_start, inspect_local)
                .chain()
                .in_set(ProbePhase::Desktop),
        );
    }
}

fn prepare_frontend(
    mut requests: Query<super::queries::RequestRow<Run, RunPhase>, super::queries::ActiveRequest>,
    facts: Facts,
    mut commands: Commands,
) {
    for row in &mut requests {
        let (entity, request, checkout, settings, mut phase, mut sequence) = (
            row.entity,
            row.request,
            row.checkout,
            row.settings,
            row.phase,
            row.sequence,
        );
        let Run { platform, .. } = request;
        if platform == "desktop" || *phase != RunPhase::Start || facts.pending(entity) {
            continue;
        }
        if platform == "web" {
            let arguments = [
                "-i",
                "tailwind.input.css",
                "-o",
                "public/style.css",
                "--watch",
            ]
            .map(OsString::from)
            .to_vec();
            commands.spawn(IoRequest::from((
                &mut *sequence,
                entity,
                None,
                SpawnProcess::from((
                    &settings.0,
                    &checkout.root.join("website"),
                    EnvVar::from((&settings.0, "TAILWINDCSS"))
                        .0
                        .filter(|value| !value.is_empty())
                        .or_else(|| {
                            EnvVar::from((&settings.0, "TAILWINDCSS_BIN"))
                                .0
                                .filter(|value| !value.is_empty())
                        })
                        .unwrap_or(OsStr::new("tailwindcss"))
                        .to_owned(),
                    arguments,
                )),
                (),
            )));
        }
        *phase = RunPhase::Execute;
    }
}

fn serve(
    mut requests: Query<super::queries::RequestRow<Run, RunPhase>, super::queries::ActiveRequest>,
    facts: Facts,
    mut commands: Commands,
) {
    for row in &mut requests {
        let (entity, request, checkout, settings, mut phase, mut sequence) = (
            row.entity,
            row.request,
            row.checkout,
            row.settings,
            row.phase,
            row.sequence,
        );
        let Run { platform, .. } = request;
        if platform == "desktop" || *phase != RunPhase::Execute || facts.pending(entity) {
            continue;
        }
        let config =
            crate::project_config::DxProjectConfig::try_from(&checkout.root).unwrap_or_default();
        let mobile_pkg = config
            .targets
            .mobile
            .as_ref()
            .map(|mobile| mobile.package.clone())
            .unwrap_or_else(|| config.project.name.clone());
        let web_dir = config
            .targets
            .web
            .as_ref()
            .and_then(|web| web.dir.as_deref())
            .unwrap_or("website");
        let cwd = if platform == "web" {
            checkout.root.join(web_dir)
        } else {
            checkout.root.clone()
        };
        let arguments = if platform == "web" {
            vec!["serve".into(), "--platform".into(), "web".into()]
        } else {
            vec![
                "serve".into(),
                "-p".into(),
                mobile_pkg.into(),
                format!("--{platform}").into(),
            ]
        };
        commands.spawn(IoRequest::from((
            &mut *sequence,
            entity,
            None,
            RunProcess::from((
                &settings.0,
                cwd.as_path(),
                EnvVar::from((&settings.0, "DX_BIN"))
                    .0
                    .unwrap_or(OsStr::new("dx"))
                    .to_owned(),
                arguments,
            )),
            (),
        )));
        *phase = RunPhase::Done;
    }
}

fn run_start_binary(
    mut requests: Query<super::queries::RequestRow<Run, RunPhase>, super::queries::ActiveRequest>,
    facts: Facts,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for row in &mut requests {
        let (entity, request, checkout, settings, mut phase, mut sequence) = (
            row.entity,
            row.request,
            row.checkout,
            row.settings,
            row.phase,
            row.sequence,
        );
        if !matches!(*phase, RunPhase::Start)
            || request.platform != "desktop"
            || facts.pending(entity)
        {
            continue;
        }
        let Ok(config) = crate::project_config::DxProjectConfig::try_from(&checkout.root) else {
            continue;
        };
        if bool::from(&config.targets) {
            continue;
        }
        if request.profile == "dev" {
            let previous = Some(
                commands
                    .spawn(IoRequest::from((
                        &mut *sequence,
                        entity,
                        None,
                        InspectPath(
                            crate::repository::CheckoutDirectory::from((checkout, "debug"))
                                .0
                                .join(".vmux-dev-ready"),
                        ),
                        PathSlot,
                    )))
                    .id(),
            );
            commands.spawn(IoRequest::from((
                &mut *sequence,
                entity,
                previous,
                CaptureOutput::from((
                    &settings.0,
                    &checkout.root,
                    "git".into(),
                    ["rev-parse", "--short=7", "HEAD"]
                        .map(OsString::from)
                        .into(),
                )),
                CommitSlot,
                true,
            )));
        } else {
            let target = crate::repository::CheckoutDirectory::from((checkout, "release"))
                .0
                .join(<(&str, &str)>::from(&config).1);
            commands.spawn(IoRequest::from((
                &mut *sequence,
                entity,
                None,
                InspectPath(target.clone()),
                PathSlot,
            )));
            commands.entity(entity).insert(Target(target));
        }
        *phase = RunPhase::Inspect;
        wake.0.wake_by_ref();
    }
}

fn run_start(
    mut requests: Query<super::queries::RequestRow<Run, RunPhase>, super::queries::ActiveRequest>,
    facts: Facts,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for row in &mut requests {
        let (entity, request, checkout, settings, mut phase, mut sequence) = (
            row.entity,
            row.request,
            row.checkout,
            row.settings,
            row.phase,
            row.sequence,
        );
        if !matches!(*phase, RunPhase::Start)
            || request.platform != "desktop"
            || facts.pending(entity)
        {
            continue;
        }
        let profile = &request.profile;
        let previous_phase = *phase;
        let product = match ProductMetadata::try_from((&settings.0, &checkout.root)) {
            Ok(product) => product,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from(error.to_string())));
                continue;
            }
        };

        let git_rev: Vec<OsString> = ["rev-parse", "--short=7", "HEAD"]
            .into_iter()
            .map(OsString::from)
            .collect();
        match profile.as_str() {
            "local" => {
                let previous = Some(
                    commands
                        .spawn(IoRequest::from((
                            &mut *sequence,
                            entity,
                            None,
                            InspectPath(
                                crate::repository::CheckoutDirectory::from((checkout, "release")).0,
                            ),
                            DirectorySlot,
                        )))
                        .id(),
                );
                commands.spawn(IoRequest::from((
                    &mut *sequence,
                    entity,
                    previous,
                    CaptureOutput::from((&settings.0, &checkout.root, "git".into(), git_rev)),
                    CommitSlot,
                    true,
                )));
            }
            "dev" => {
                let ready = crate::repository::CheckoutDirectory::from((checkout, "debug"))
                    .0
                    .join(".vmux-dev-ready");
                let previous = Some(
                    commands
                        .spawn(IoRequest::from((
                            &mut *sequence,
                            entity,
                            None,
                            InspectPath(ready),
                            PathSlot,
                        )))
                        .id(),
                );
                commands.spawn(IoRequest::from((
                    &mut *sequence,
                    entity,
                    previous,
                    CaptureOutput::from((&settings.0, &checkout.root, "git".into(), git_rev)),
                    CommitSlot,
                    true,
                )));
            }
            _ => {
                let target = crate::repository::CheckoutDirectory::from((checkout, "release"))
                    .0
                    .join(format!("{}.app", &product["VMUX_HOST_NAME"]));
                commands.spawn(IoRequest::from((
                    &mut *sequence,
                    entity,
                    None,
                    InspectPath(target.clone()),
                    PathSlot,
                )));
                commands.entity(entity).insert(Target(target));
            }
        }
        *phase = RunPhase::Inspect;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn inspect_local(
    mut requests: Query<super::queries::RequestRow<Run, RunPhase>, super::queries::ActiveRequest>,
    facts: Facts,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for row in &mut requests {
        let (entity, request, checkout, settings, mut phase, mut sequence) = (
            row.entity,
            row.request,
            row.checkout,
            row.settings,
            row.phase,
            row.sequence,
        );
        if !matches!(*phase, RunPhase::Inspect) {
            continue;
        }

        let Run {
            profile, platform, ..
        } = request;
        if platform != "desktop" || profile != "local" {
            continue;
        }
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let config = match crate::project_config::DxProjectConfig::try_from(&checkout.root) {
            Ok(config) => config,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from(error.to_string())));
                continue;
            }
        };
        if !bool::from(&config.targets) {
            match facts.get::<_, PathSlot>(entity) {
                Some(PathMetadata(Some(metadata))) if metadata.is_file() => {
                    *phase = RunPhase::Execute;
                }
                Some(_) => {
                    *phase = RunPhase::Missing;
                }
                None => continue,
            }
            if *phase != previous_phase {
                wake.0.wake_by_ref();
            }
            continue;
        }
        if let Err(error) = ProductMetadata::try_from((&settings.0, &checkout.root)) {
            commands
                .entity(entity)
                .insert(Failed(Failure::from(error.to_string())));
            continue;
        }

        match facts.get::<_, DirectorySlot>(entity) {
            Some(PathMetadata(None)) => {
                *phase = RunPhase::Missing;
                wake.0.wake_by_ref();
                continue;
            }
            Some(PathMetadata(Some(metadata))) if metadata.is_dir() => {}
            Some(PathMetadata(Some(_))) => {
                commands.entity(entity).insert(Failed(Failure::from(
                    "Local release target is not a directory",
                )));
                continue;
            }
            None => continue,
        }
        commands.spawn(IoRequest::from((
            &mut *sequence,
            entity,
            None,
            ReadDirectory(crate::repository::CheckoutDirectory::from((checkout, "release")).0),
            EntriesSlot,
        )));
        *phase = RunPhase::Inputs;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

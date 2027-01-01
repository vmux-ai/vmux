use super::Complete;
use super::DecideStep;
use super::Failed;
use super::IoRequest;
use super::queries::{Facts, RequestRowItem, SnapshotRequestRowItem};
use super::requests::Compile;
use super::requests::CompilePhase;
use super::requests::Invoke;
use super::requests::InvokePhase;
use super::requests::Snapshot;
use super::requests::SnapshotPhase;
use super::requests::StopPhase;
use super::state::PathSlot;
use super::state::StdlibSlot;
use super::state::TemporarySlot;
use crate::debug::jobs::CaptureOutput;
use crate::debug::jobs::CloneExecutable;
use crate::debug::jobs::CreateTemporary;
use crate::debug::jobs::InspectPath;
use crate::debug::jobs::PathMetadata;
use crate::debug::jobs::RunProcess;
use crate::debug::jobs::TemporaryValue;
use crate::environment::EnvVar;
use crate::execution::Failure;
use crate::workspace::metadata::Executable;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::ffi::OsStr;
use std::ffi::OsString;
use vmux_ecs::JobWake;

pub(super) struct CommandsPlugin;

impl bevy_app::Plugin for CommandsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, stop.in_set(DecideStep::Stop))
            .add_systems(
                Update,
                (compile, snapshot, invoke)
                    .chain()
                    .in_set(DecideStep::Commands),
            );
    }
}

fn stop(
    mut requests: Query<
        super::queries::RequestRow<super::requests::Stop, StopPhase>,
        super::queries::ActiveRequest,
    >,
    facts: Facts,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for RequestRowItem {
        entity,
        checkout,
        settings,
        mut phase,
        mut sequence,
        ..
    } in &mut requests
    {
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        match *phase {
            StopPhase::Start => {
                commands.spawn(IoRequest::from((
                    &mut *sequence,
                    entity,
                    None,
                    CaptureOutput::from((
                        &settings.0,
                        &checkout.root,
                        EnvVar::from((&settings.0, "RUSTC"))
                            .0
                            .unwrap_or(OsStr::new("rustc"))
                            .to_owned(),
                        ["--print", "target-libdir"].map(OsString::from).into(),
                    )),
                    StdlibSlot,
                )));
                *phase = StopPhase::Execute;
            }
            StopPhase::Execute => {
                let Some(stdlib) = facts.text::<StdlibSlot>(entity) else {
                    continue;
                };
                let debug = crate::repository::CheckoutDirectory::from((checkout, "debug")).0;
                let mut environment = settings.0.clone();
                environment.values.remove(OsStr::new("CEF_PATH"));
                environment.values.insert(
                    ("DYLD_LIBRARY_PATH").into(),
                    (format!(
                        "{}:{}:{}",
                        stdlib.trim(),
                        debug.join("deps").display(),
                        EnvVar::from((&settings.0, "DYLD_LIBRARY_PATH"))
                            .0
                            .unwrap_or(OsStr::new(""))
                            .to_string_lossy()
                    ))
                    .into(),
                );
                commands.spawn(IoRequest::from((
                    &mut *sequence,
                    entity,
                    None,
                    RunProcess::from((
                        &environment,
                        checkout.root.as_path(),
                        debug.join("vmux").into_os_string(),
                        ["service", "stop"].map(OsString::from).into(),
                    )),
                    (),
                )));
                *phase = StopPhase::Done;
            }
            StopPhase::Done => {
                commands.entity(entity).insert(Complete);
            }
        }

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn compile(
    mut requests: Query<
        super::queries::RequestRow<Compile, CompilePhase>,
        super::queries::ActiveRequest,
    >,
    facts: Facts,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for RequestRowItem {
        entity,
        request,
        checkout,
        settings,
        mut phase,
        mut sequence,
    } in &mut requests
    {
        let Compile {
            package,
            binary,
            manifest,
        } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;

        if *phase == CompilePhase::Start {
            let mut environment = settings.0.clone();
            environment.values.remove(OsStr::new("CARGO_BUILD_TARGET"));
            let arguments = vec![
                "build".into(),
                "--locked".into(),
                "--manifest-path".into(),
                manifest.as_os_str().into(),
                "-p".into(),
                package.as_str().into(),
                "--bin".into(),
                binary.as_str().into(),
                "--target".into(),
                env!("VMUX_DX_HOST_TARGET").into(),
                "--target-dir".into(),
                checkout.target.as_os_str().into(),
            ];
            commands.spawn(IoRequest::from((
                &mut *sequence,
                entity,
                None,
                RunProcess::from((
                    &environment,
                    checkout.root.as_path(),
                    "cargo".into(),
                    arguments,
                )),
                (),
            )));
            *phase = CompilePhase::Done;
        } else {
            commands.entity(entity).insert(Complete);
        }

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn snapshot(
    mut requests: Query<super::queries::SnapshotRequestRow, super::queries::ActiveRequest>,
    facts: Facts,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for SnapshotRequestRowItem {
        entity,
        request,
        checkout,
        mut phase,
        mut sequence,
    } in &mut requests
    {
        let Snapshot { binary } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;

        let source = crate::repository::CheckoutDirectory::from((checkout, "debug"))
            .0
            .join(binary);
        match *phase {
            SnapshotPhase::Start => {
                commands.spawn(IoRequest::from((
                    &mut *sequence,
                    entity,
                    None,
                    InspectPath(source),
                    PathSlot,
                )));
                *phase = SnapshotPhase::Inspect;
            }
            SnapshotPhase::Inspect => {
                let valid = matches!(facts.get::<_, PathSlot>(entity), Some(PathMetadata(Some(metadata))) if metadata.is_file() && metadata.len() <= 64 * 1024 * 1024 && crate::platform::ExecutableFile::from(metadata).0);
                if !valid {
                    commands.entity(entity).insert(Failed(Failure::from(
                        "Workspace provider build produced no bounded executable",
                    )));
                    continue;
                }
                commands.spawn(IoRequest::from((
                    &mut *sequence,
                    entity,
                    None,
                    CreateTemporary,
                    TemporarySlot,
                )));
                *phase = SnapshotPhase::Copy;
            }
            SnapshotPhase::Copy => {
                let Some(TemporaryValue(temporary)) = facts.get::<_, TemporarySlot>(entity) else {
                    continue;
                };
                let path = temporary.path.join("provider");
                let previous = Some(
                    commands
                        .spawn(IoRequest::from((
                            &mut *sequence,
                            entity,
                            None,
                            CloneExecutable(source, path.clone()),
                            (),
                        )))
                        .id(),
                );
                commands.spawn(IoRequest::from((
                    &mut *sequence,
                    entity,
                    previous,
                    InspectPath(path),
                    PathSlot,
                )));
                *phase = SnapshotPhase::Check;
            }
            SnapshotPhase::Check => {
                let valid = matches!(facts.get::<_, PathSlot>(entity), Some(PathMetadata(Some(metadata))) if metadata.is_file() && metadata.len() <= 64 * 1024 * 1024 && crate::platform::ExecutableFile::from(metadata).0);
                if !valid {
                    commands.entity(entity).insert(Failed(Failure::from(
                        "Workspace executable snapshot is incomplete",
                    )));
                    continue;
                }
                let Some(TemporaryValue(temporary)) = facts.get::<_, TemporarySlot>(entity) else {
                    continue;
                };
                let executable =
                    Executable::from((temporary.path.join("provider"), temporary.clone()));
                commands.entity(entity).insert((Complete, executable));
            }
        }

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn invoke(
    mut requests: Query<
        super::queries::RequestRow<Invoke, InvokePhase>,
        super::queries::ActiveRequest,
    >,
    facts: Facts,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for RequestRowItem {
        entity,
        request,
        checkout,
        settings,
        mut phase,
        mut sequence,
    } in &mut requests
    {
        let Invoke { arguments } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;

        if *phase == InvokePhase::Start {
            let Some(program) = EnvVar::from((&settings.0, "VMUX_DX_PROVIDER_EXECUTABLE")).0 else {
                commands.entity(entity).insert(Failed(Failure::from(
                    "Workspace executable snapshot is missing",
                )));
                continue;
            };
            let mut environment = settings.0.clone();
            environment
                .values
                .insert(("VMUX_DX_PROVIDER_CHILD").into(), ("1").into());
            commands.spawn(IoRequest::from((
                &mut *sequence,
                entity,
                None,
                RunProcess::from((
                    &environment,
                    checkout.root.as_path(),
                    program.to_owned(),
                    arguments.clone(),
                )),
                (),
            )));
            *phase = InvokePhase::Done;
        } else {
            commands.entity(entity).insert(Complete);
        }

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

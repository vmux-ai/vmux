use super::Complete;
use super::DecideStep;
use super::Failed;
use super::IoWriter;
use super::queries::Facts;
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
use crate::execution::Failure;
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
    mut io: IoWriter,
) {
    for (entity, _, checkout, settings, mut phase, mut sequence) in &mut requests {
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let mut previous = None;
        match *phase {
            StopPhase::Start => {
                io.request(
                    &mut sequence,
                    entity,
                    &mut previous,
                    CaptureOutput::new(
                        &settings.0,
                        &checkout.root,
                        settings
                            .0
                            .get("RUSTC")
                            .unwrap_or(OsStr::new("rustc"))
                            .to_owned(),
                        ["--print", "target-libdir"].map(OsString::from).into(),
                    ),
                    StdlibSlot,
                    false,
                );
                *phase = StopPhase::Execute;
            }
            StopPhase::Execute => {
                let Some(stdlib) = facts.text::<StdlibSlot>(entity) else {
                    continue;
                };
                let debug = crate::repository::CheckoutDirectory::from((checkout, "debug")).0;
                let mut environment = settings.0.clone();
                environment.remove("CEF_PATH");
                environment.set(
                    "DYLD_LIBRARY_PATH",
                    format!(
                        "{}:{}:{}",
                        stdlib.trim(),
                        debug.join("deps").display(),
                        settings
                            .0
                            .get("DYLD_LIBRARY_PATH")
                            .unwrap_or(OsStr::new(""))
                            .to_string_lossy()
                    ),
                );
                io.request(
                    &mut sequence,
                    entity,
                    &mut previous,
                    RunProcess::new(
                        &environment,
                        &checkout.root,
                        debug.join("vmux").into_os_string(),
                        ["service", "stop"].map(OsString::from).into(),
                    ),
                    (),
                    false,
                );
                *phase = StopPhase::Done;
            }
            StopPhase::Done => {
                io.commands.entity(entity).insert(Complete);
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
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        let Compile {
            package,
            binary,
            manifest,
        } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let mut previous = None;

        if *phase == CompilePhase::Start {
            let mut environment = settings.0.clone();
            environment.remove("CARGO_BUILD_TARGET");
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
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                RunProcess::new(&environment, &checkout.root, "cargo".into(), arguments),
                (),
                false,
            );
            *phase = CompilePhase::Done;
        } else {
            io.commands.entity(entity).insert(Complete);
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
    mut io: IoWriter,
) {
    for (entity, request, checkout, mut phase, mut sequence) in &mut requests {
        let Snapshot { binary } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let mut previous = None;

        let source = crate::repository::CheckoutDirectory::from((checkout, "debug"))
            .0
            .join(binary);
        match *phase {
            SnapshotPhase::Start => {
                io.request(
                    &mut sequence,
                    entity,
                    &mut previous,
                    InspectPath(source),
                    PathSlot,
                    false,
                );
                *phase = SnapshotPhase::Inspect;
            }
            SnapshotPhase::Inspect => {
                let valid = matches!(facts.get::<_, PathSlot>(entity), Some(PathMetadata(Some(metadata))) if metadata.is_file() && metadata.len() <= 64 * 1024 * 1024 && crate::platform::ExecutableFile::from(metadata).0);
                if !valid {
                    io.commands.entity(entity).insert(Failed(Failure::message(
                        "Workspace provider build produced no bounded executable",
                    )));
                    continue;
                }
                io.request(
                    &mut sequence,
                    entity,
                    &mut previous,
                    CreateTemporary,
                    TemporarySlot,
                    false,
                );
                *phase = SnapshotPhase::Copy;
            }
            SnapshotPhase::Copy => {
                let Some(TemporaryValue(temporary)) = facts.get::<_, TemporarySlot>(entity) else {
                    continue;
                };
                let path = temporary.path().join("provider");
                io.request(
                    &mut sequence,
                    entity,
                    &mut previous,
                    CloneExecutable(source, path.clone()),
                    (),
                    false,
                );
                io.request(
                    &mut sequence,
                    entity,
                    &mut previous,
                    InspectPath(path),
                    PathSlot,
                    false,
                );
                *phase = SnapshotPhase::Check;
            }
            SnapshotPhase::Check => {
                let valid = matches!(facts.get::<_, PathSlot>(entity), Some(PathMetadata(Some(metadata))) if metadata.is_file() && metadata.len() <= 64 * 1024 * 1024 && crate::platform::ExecutableFile::from(metadata).0);
                if !valid {
                    io.commands.entity(entity).insert(Failed(Failure::message(
                        "Workspace executable snapshot is incomplete",
                    )));
                    continue;
                }
                let Some(TemporaryValue(temporary)) = facts.get::<_, TemporarySlot>(entity) else {
                    continue;
                };
                let executable = crate::workspace::metadata::Executable::new(
                    temporary.path().join("provider"),
                    temporary.clone(),
                );
                io.commands.entity(entity).insert((Complete, executable));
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
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        let Invoke { arguments } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let mut previous = None;

        if *phase == InvokePhase::Start {
            let Some(program) = settings.0.get("VMUX_DX_PROVIDER_EXECUTABLE") else {
                io.commands.entity(entity).insert(Failed(Failure::message(
                    "Workspace executable snapshot is missing",
                )));
                continue;
            };
            let mut environment = settings.0.clone();
            environment.set("VMUX_DX_PROVIDER_CHILD", "1");
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                RunProcess::new(
                    &environment,
                    &checkout.root,
                    program.to_owned(),
                    arguments.clone(),
                ),
                (),
                false,
            );
            *phase = InvokePhase::Done;
        } else {
            io.commands.entity(entity).insert(Complete);
        }

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

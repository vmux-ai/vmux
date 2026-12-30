use std::env;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Cwd, JobWake, OperationState, Order};

use crate::Settings;
use crate::debug::jobs::{CreateDirectory, ProbeOutput, ProbeProcess, RunProcess, ToolOutput};
use crate::debug::{Complete, Facts, Failed, Io, IoRequest, Root, Sequence, Stage, Work};
use crate::execution::Failure;
use crate::platform::CefSdkCacheDir;
use crate::repository::Checkout;
use crate::tui::progress_feed::ProgressFeed;

pub(crate) use state::Slot;
use state::{
    Bytes, CargoVersionSlot, Directory, DirectoryReads, ForDirectory, HashesSlot, Input, KeySlot,
    Listed, MarkerSlot, Original, OutputText, Phase, ProbeSlot, RustcVersionSlot, Scanned,
};

mod seed;
mod state;

pub(crate) struct CargoPlugin;

impl bevy_app::Plugin for CargoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(seed::SeedPlugin)
            .configure_sets(
                Update,
                (Step::Execute, Step::Seed).chain().in_set(Stage::Decide),
            )
            .configure_sets(
                Update,
                (ExecuteStep::Prepare, ExecuteStep::Run)
                    .chain()
                    .in_set(Step::Execute),
            )
            .add_systems(
                Update,
                (prepare, cache).chain().in_set(ExecuteStep::Prepare),
            )
            .add_systems(
                Update,
                (probe_version, probe_compiler, execute)
                    .chain()
                    .in_set(ExecuteStep::Run),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Step {
    Execute,
    Seed,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ExecuteStep {
    Prepare,
    Run,
}

#[derive(Component, Clone)]
#[require(Work, Phase)]
pub struct Run {
    pub arguments: Vec<OsString>,
}

impl Run {
    pub fn new(arguments: &[&str]) -> Self {
        let mut values = Vec::new();
        for argument in arguments {
            values.push(OsString::from(argument));
        }
        Self { arguments: values }
    }
}

type RequestRow = (
    Entity,
    &'static Run,
    &'static Checkout,
    &'static mut Settings,
    &'static mut Phase,
    &'static mut Sequence,
);

type RequestFilter = (With<Root>, Without<Io>, Without<Complete>, Without<Failed>);

type OutputRow = (
    EntityRef<'static>,
    &'static Order,
    &'static ChildOf,
    &'static OperationState,
);

type OutputFilter = (
    With<Io>,
    With<ToolOutput>,
    With<Slot>,
    Or<(
        With<CargoVersionSlot>,
        With<RustcVersionSlot>,
        With<HashesSlot>,
        With<KeySlot>,
    )>,
);

fn prepare(
    mut requests: Query<RequestRow, RequestFilter>,
    mut commands: Commands,
    wake: Res<JobWake>,
) {
    for (entity, request, checkout, mut settings, mut phase, _) in &mut requests {
        if *phase != Phase::Start {
            continue;
        }
        commands.entity(entity).insert(Original(
            settings.0.get("CARGO_INCREMENTAL").map(OsStr::to_owned),
        ));
        let incremental = settings
            .0
            .incremental(request.arguments.first().map(OsString::as_os_str))
            .to_owned();
        settings.0.set("CARGO_INCREMENTAL", incremental);
        settings
            .0
            .set("VMUX_TARGET_LOCK_TARGET", checkout.target.as_os_str());
        settings
            .0
            .set("VMUX_TARGET_LOCK_OWNER_PID", process::id().to_string());
        settings
            .0
            .set("VMUX_BUILD_STORAGE_TARGET", checkout.target.as_os_str());
        settings
            .0
            .set("VMUX_BUILD_STORAGE_ROOT", checkout.root.as_os_str());
        let executable = match env::current_exe() {
            Ok(executable) => executable,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        settings.0.set("VMUX_DX_BIN", executable.as_os_str());
        if let Some(binary) = settings
            .0
            .get("TAILWINDCSS_BIN")
            .filter(|value| !value.is_empty())
            .map(OsStr::to_owned)
        {
            settings.0.set("TAILWINDCSS", binary);
        } else if let Some(binary) = settings
            .0
            .get("TAILWINDCSS")
            .filter(|value| !value.is_empty())
            .map(OsStr::to_owned)
        {
            settings.0.set("TAILWINDCSS_BIN", binary);
        }
        *phase = Phase::Cache;
        wake.0.wake_by_ref();
    }
}

fn cache(
    mut requests: Query<RequestRow, RequestFilter>,
    mut commands: Commands,
    wake: Res<JobWake>,
) {
    for (entity, _, checkout, mut settings, mut phase, mut sequence) in &mut requests {
        if *phase != Phase::Cache {
            continue;
        }
        let cache = match settings.0.get("VMUX_CEF_SDK_CACHE") {
            Some(path) if !path.is_empty() => Some(PathBuf::from(path)),
            _ if settings.0.get("CI") != Some(OsStr::new("true")) => {
                let home = match settings.0.required("HOME") {
                    Ok(home) => PathBuf::from(home),
                    Err(error) => {
                        commands
                            .entity(entity)
                            .insert(Failed(Failure::from_error(error)));
                        continue;
                    }
                };
                Some(
                    CefSdkCacheDir::from((
                        home.as_path(),
                        settings.0.get("XDG_CACHE_HOME").map(Path::new),
                    ))
                    .0,
                )
            }
            _ => None,
        };
        settings.0.remove("CEF_PATH");
        let mut previous = None;
        if let Some(cache) = cache {
            previous = Some(
                commands
                    .spawn(IoRequest::from((
                        &mut *sequence,
                        entity,
                        previous,
                        CreateDirectory(cache.clone()),
                        (),
                    )))
                    .id(),
            );
            settings.0.set("CEF_PATH", cache.as_os_str());
        }
        if settings.0.get("VMUX_DISABLE_SCCACHE") == Some(OsStr::new("1")) {
            *phase = Phase::Execute;
        } else {
            commands.spawn(IoRequest::from((
                &mut *sequence,
                entity,
                previous,
                ProbeProcess {
                    environment: settings.0.clone(),
                    cwd: checkout.root.clone(),
                    program: "sccache".into(),
                    arguments: vec!["--version".into()],
                },
                (Slot, ProbeSlot),
            )));
            *phase = Phase::VersionProbe;
        }
        wake.0.wake_by_ref();
    }
}

fn probe_version(
    mut requests: Query<RequestRow, RequestFilter>,
    facts: Facts,
    probes: Query<
        (&ProbeOutput, &Order, &ChildOf, &OperationState),
        (With<Io>, With<Slot>, With<ProbeSlot>),
    >,
    mut commands: Commands,
    wake: Res<JobWake>,
) {
    for (entity, _, checkout, settings, mut phase, mut sequence) in &mut requests {
        if *phase != Phase::VersionProbe || facts.pending(entity) {
            continue;
        }
        let Some(ProbeOutput(output)) = probes
            .iter()
            .filter(|(_, _, parent, state)| {
                parent.parent() == entity && **state == OperationState::Succeeded
            })
            .max_by_key(|(_, order, _, _)| order.0)
            .map(|(output, _, _, _)| output)
        else {
            continue;
        };
        if output.as_ref().is_ok_and(|output| output.status.success()) {
            let compiler = settings
                .0
                .get("RUSTC")
                .unwrap_or(OsStr::new("rustc"))
                .to_owned();
            commands.spawn(IoRequest::from((
                &mut *sequence,
                entity,
                None,
                ProbeProcess {
                    environment: settings.0.clone(),
                    cwd: checkout.root.clone(),
                    program: "sccache".into(),
                    arguments: vec![compiler, "-vV".into()],
                },
                (Slot, ProbeSlot),
            )));
            *phase = Phase::CompilerProbe;
        } else {
            *phase = Phase::Execute;
        }
        wake.0.wake_by_ref();
    }
}

fn probe_compiler(
    mut requests: Query<RequestRow, RequestFilter>,
    facts: Facts,
    probes: Query<
        (&ProbeOutput, &Order, &ChildOf, &OperationState),
        (With<Io>, With<Slot>, With<ProbeSlot>),
    >,
    wake: Res<JobWake>,
) {
    for (entity, _, _, mut settings, mut phase, _) in &mut requests {
        if *phase != Phase::CompilerProbe || facts.pending(entity) {
            continue;
        }
        let Some(ProbeOutput(output)) = probes
            .iter()
            .filter(|(_, _, parent, state)| {
                parent.parent() == entity && **state == OperationState::Succeeded
            })
            .max_by_key(|(_, order, _, _)| order.0)
            .map(|(output, _, _, _)| output)
        else {
            continue;
        };
        if output.as_ref().is_ok_and(|output| output.status.success()) {
            for name in ["CMAKE_C_COMPILER_LAUNCHER", "CMAKE_CXX_COMPILER_LAUNCHER"] {
                if !settings.0.present(name) {
                    settings.0.set(name, "sccache");
                }
            }
            if settings.0.get("CI") != Some(OsStr::new("true"))
                && !settings.0.present("RUSTC_WRAPPER")
                && settings.0.get("CARGO_INCREMENTAL") != Some(OsStr::new("1"))
            {
                settings.0.set("RUSTC_WRAPPER", "sccache");
            }
        }
        *phase = Phase::Execute;
        wake.0.wake_by_ref();
    }
}

fn execute(
    mut requests: Query<RequestRow, RequestFilter>,
    facts: Facts,
    mut commands: Commands,
    wake: Res<JobWake>,
) {
    for (entity, request, checkout, mut settings, mut phase, mut sequence) in &mut requests {
        if *phase != Phase::Execute || facts.pending(entity) {
            continue;
        }
        let incremental = settings
            .0
            .incremental(request.arguments.first().map(OsString::as_os_str))
            .to_owned();
        settings.0.set("CARGO_INCREMENTAL", incremental);
        let program = settings
            .0
            .get("CARGO_BIN")
            .unwrap_or(OsStr::new("cargo"))
            .to_owned();
        let mut arguments = request.arguments.clone();
        if ProgressFeed::global().is_quiet()
            && matches!(
                arguments.first().and_then(|arg| arg.to_str()),
                Some("build" | "check" | "clippy")
            )
            && !arguments.iter().any(|arg| {
                arg.to_str()
                    .is_some_and(|s| s == "--message-format" || s.starts_with("--message-format="))
            })
        {
            let insert_at = arguments
                .iter()
                .position(|arg| arg == "--")
                .unwrap_or(arguments.len());
            arguments.insert(insert_at, OsString::from("--message-format=json"));
        }
        commands.spawn(IoRequest::from((
            &mut *sequence,
            entity,
            None,
            RunProcess::from((&settings.0, checkout.root.as_path(), program, arguments)),
            (),
        )));
        if matches!(
            request
                .arguments
                .first()
                .and_then(|argument| argument.to_str()),
            Some("bench" | "build" | "check" | "clippy" | "doc" | "rustc" | "test")
        ) && settings.0.get("CI") != Some(OsStr::new("true"))
        {
            commands.spawn((
                Name::new(checkout.root.display().to_string()),
                Cwd(checkout.root.clone()),
                Directory,
                ChildOf(entity),
            ));
            *phase = Phase::Scan;
        } else {
            *phase = Phase::Done;
        }
        wake.0.wake_by_ref();
    }
}

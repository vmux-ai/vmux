use std::env;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::{QueryData, QueryFilter};
use vmux_ecs::{Cwd, JobWake, OperationState, Order};

use crate::Settings;
use crate::debug::jobs::{CreateDirectory, ProbeOutput, ProbeProcess, RunProcess, ToolOutput};
use crate::debug::{Complete, Facts, Failed, Io, IoRequest, Root, Sequence, Stage, Work};
use crate::execution::Failure;
use crate::platform::CefSdkCacheDir;
use crate::repository::Checkout;
use crate::tui::progress_feed::FEED;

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

impl<'a, A: AsRef<[&'a str]>> From<A> for Run {
    fn from(arguments: A) -> Self {
        let mut values = Vec::new();
        for argument in arguments.as_ref() {
            values.push(OsString::from(argument));
        }
        Self { arguments: values }
    }
}

#[derive(QueryData)]
#[query_data(mutable)]
struct RequestRow {
    entity: Entity,
    request: &'static Run,
    checkout: &'static Checkout,
    settings: &'static mut Settings,
    phase: &'static mut Phase,
    sequence: &'static mut Sequence,
}

#[derive(QueryFilter)]
struct RequestFilter {
    _root: With<Root>,
    _not_io: Without<Io>,
    _incomplete: Without<Complete>,
    _unfailed: Without<Failed>,
}

#[derive(QueryData)]
struct OutputRow {
    entity: EntityRef<'static>,
    order: &'static Order,
    parent: &'static ChildOf,
    state: &'static OperationState,
}

#[derive(QueryFilter)]
struct OutputFilter {
    _io: With<Io>,
    _output: With<ToolOutput>,
    _slot: With<Slot>,
    _kind: Or<(
        With<CargoVersionSlot>,
        With<RustcVersionSlot>,
        With<HashesSlot>,
        With<KeySlot>,
    )>,
}

fn prepare(
    mut requests: Query<RequestRow, RequestFilter>,
    mut commands: Commands,
    wake: Res<JobWake>,
) {
    for mut row in &mut requests {
        if *row.phase != Phase::Start {
            continue;
        }
        commands.entity(row.entity).insert(Original(
            row.settings.0.get("CARGO_INCREMENTAL").map(OsStr::to_owned),
        ));
        let incremental = row
            .settings
            .0
            .incremental(row.request.arguments.first().map(OsString::as_os_str))
            .to_owned();
        row.settings.0.set("CARGO_INCREMENTAL", incremental);
        row.settings
            .0
            .set("VMUX_TARGET_LOCK_TARGET", row.checkout.target.as_os_str());
        row.settings
            .0
            .set("VMUX_TARGET_LOCK_OWNER_PID", process::id().to_string());
        row.settings
            .0
            .set("VMUX_BUILD_STORAGE_TARGET", row.checkout.target.as_os_str());
        row.settings
            .0
            .set("VMUX_BUILD_STORAGE_ROOT", row.checkout.root.as_os_str());
        let executable = match env::current_exe() {
            Ok(executable) => executable,
            Err(error) => {
                commands
                    .entity(row.entity)
                    .insert(Failed(Failure::from(error.to_string())));
                continue;
            }
        };
        row.settings.0.set("VMUX_DX_BIN", executable.as_os_str());
        if let Some(binary) = row
            .settings
            .0
            .get("TAILWINDCSS_BIN")
            .filter(|value| !value.is_empty())
            .map(OsStr::to_owned)
        {
            row.settings.0.set("TAILWINDCSS", binary);
        } else if let Some(binary) = row
            .settings
            .0
            .get("TAILWINDCSS")
            .filter(|value| !value.is_empty())
            .map(OsStr::to_owned)
        {
            row.settings.0.set("TAILWINDCSS_BIN", binary);
        }
        *row.phase = Phase::Cache;
        wake.0.wake_by_ref();
    }
}

fn cache(
    mut requests: Query<RequestRow, RequestFilter>,
    mut commands: Commands,
    wake: Res<JobWake>,
) {
    for mut row in &mut requests {
        if *row.phase != Phase::Cache {
            continue;
        }
        let cache = match row.settings.0.get("VMUX_CEF_SDK_CACHE") {
            Some(path) if !path.is_empty() => Some(PathBuf::from(path)),
            _ if row.settings.0.get("CI") != Some(OsStr::new("true")) => {
                let home = match row.settings.0.required("HOME") {
                    Ok(home) => PathBuf::from(home),
                    Err(error) => {
                        commands
                            .entity(row.entity)
                            .insert(Failed(Failure::from(error)));
                        continue;
                    }
                };
                Some(
                    CefSdkCacheDir::from((
                        home.as_path(),
                        row.settings.0.get("XDG_CACHE_HOME").map(Path::new),
                    ))
                    .0,
                )
            }
            _ => None,
        };
        row.settings.0.remove("CEF_PATH");
        let mut previous = None;
        if let Some(cache) = cache {
            previous = Some(
                commands
                    .spawn(IoRequest::from((
                        &mut *row.sequence,
                        row.entity,
                        previous,
                        CreateDirectory(cache.clone()),
                        (),
                    )))
                    .id(),
            );
            row.settings.0.set("CEF_PATH", cache.as_os_str());
        }
        if row.settings.0.get("VMUX_DISABLE_SCCACHE") == Some(OsStr::new("1")) {
            *row.phase = Phase::Execute;
        } else {
            commands.spawn(IoRequest::from((
                &mut *row.sequence,
                row.entity,
                previous,
                ProbeProcess {
                    environment: row.settings.0.clone(),
                    cwd: row.checkout.root.clone(),
                    program: "sccache".into(),
                    arguments: vec!["--version".into()],
                },
                (Slot, ProbeSlot),
            )));
            *row.phase = Phase::VersionProbe;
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
    for mut row in &mut requests {
        if *row.phase != Phase::VersionProbe || facts.pending(row.entity) {
            continue;
        }
        let Some(ProbeOutput(output)) = probes
            .iter()
            .filter(|(_, _, parent, state)| {
                parent.parent() == row.entity && **state == OperationState::Succeeded
            })
            .max_by_key(|(_, order, _, _)| order.0)
            .map(|(output, _, _, _)| output)
        else {
            continue;
        };
        if output.as_ref().is_ok_and(|output| output.status.success()) {
            let compiler = row
                .settings
                .0
                .get("RUSTC")
                .unwrap_or(OsStr::new("rustc"))
                .to_owned();
            commands.spawn(IoRequest::from((
                &mut *row.sequence,
                row.entity,
                None,
                ProbeProcess {
                    environment: row.settings.0.clone(),
                    cwd: row.checkout.root.clone(),
                    program: "sccache".into(),
                    arguments: vec![compiler, "-vV".into()],
                },
                (Slot, ProbeSlot),
            )));
            *row.phase = Phase::CompilerProbe;
        } else {
            *row.phase = Phase::Execute;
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
    for mut row in &mut requests {
        if *row.phase != Phase::CompilerProbe || facts.pending(row.entity) {
            continue;
        }
        let Some(ProbeOutput(output)) = probes
            .iter()
            .filter(|(_, _, parent, state)| {
                parent.parent() == row.entity && **state == OperationState::Succeeded
            })
            .max_by_key(|(_, order, _, _)| order.0)
            .map(|(output, _, _, _)| output)
        else {
            continue;
        };
        if output.as_ref().is_ok_and(|output| output.status.success()) {
            for name in ["CMAKE_C_COMPILER_LAUNCHER", "CMAKE_CXX_COMPILER_LAUNCHER"] {
                if !row.settings.0.present(name) {
                    row.settings.0.set(name, "sccache");
                }
            }
            if row.settings.0.get("CI") != Some(OsStr::new("true"))
                && !row.settings.0.present("RUSTC_WRAPPER")
                && row.settings.0.get("CARGO_INCREMENTAL") != Some(OsStr::new("1"))
            {
                row.settings.0.set("RUSTC_WRAPPER", "sccache");
            }
        }
        *row.phase = Phase::Execute;
        wake.0.wake_by_ref();
    }
}

fn execute(
    mut requests: Query<RequestRow, RequestFilter>,
    facts: Facts,
    mut commands: Commands,
    wake: Res<JobWake>,
) {
    for mut row in &mut requests {
        if *row.phase != Phase::Execute || facts.pending(row.entity) {
            continue;
        }
        let incremental = row
            .settings
            .0
            .incremental(row.request.arguments.first().map(OsString::as_os_str))
            .to_owned();
        row.settings.0.set("CARGO_INCREMENTAL", incremental);
        let program = row
            .settings
            .0
            .get("CARGO_BIN")
            .unwrap_or(OsStr::new("cargo"))
            .to_owned();
        let mut arguments = row.request.arguments.clone();
        if bool::from(&*FEED)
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
            &mut *row.sequence,
            row.entity,
            None,
            RunProcess::from((
                &row.settings.0,
                row.checkout.root.as_path(),
                program,
                arguments,
            )),
            (),
        )));
        if matches!(
            row.request
                .arguments
                .first()
                .and_then(|argument| argument.to_str()),
            Some("bench" | "build" | "check" | "clippy" | "doc" | "rustc" | "test")
        ) && row.settings.0.get("CI") != Some(OsStr::new("true"))
        {
            commands.spawn((
                Name::new(row.checkout.root.display().to_string()),
                Cwd(row.checkout.root.clone()),
                Directory,
                ChildOf(row.entity),
            ));
            *row.phase = Phase::Scan;
        } else {
            *row.phase = Phase::Done;
        }
        wake.0.wake_by_ref();
    }
}

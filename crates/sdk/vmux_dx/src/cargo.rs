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
use crate::environment::{CargoIncremental, EnvPresent, EnvVar, RequiredEnvVar};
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
            EnvVar::from((&row.settings.0, "CARGO_INCREMENTAL"))
                .0
                .map(OsStr::to_owned),
        ));
        let incremental = CargoIncremental::from((
            &row.settings.0,
            row.request.arguments.first().map(OsString::as_os_str),
        ))
        .0
        .to_owned();
        row.settings
            .0
            .values
            .insert(("CARGO_INCREMENTAL").into(), incremental);
        row.settings.0.values.insert(
            ("VMUX_TARGET_LOCK_TARGET").into(),
            (row.checkout.target.as_os_str()).into(),
        );
        row.settings.0.values.insert(
            ("VMUX_TARGET_LOCK_OWNER_PID").into(),
            (process::id().to_string()).into(),
        );
        row.settings.0.values.insert(
            ("VMUX_BUILD_STORAGE_TARGET").into(),
            (row.checkout.target.as_os_str()).into(),
        );
        row.settings.0.values.insert(
            ("VMUX_BUILD_STORAGE_ROOT").into(),
            (row.checkout.root.as_os_str()).into(),
        );
        let executable = match env::current_exe() {
            Ok(executable) => executable,
            Err(error) => {
                commands
                    .entity(row.entity)
                    .insert(Failed(Failure::from(error.to_string())));
                continue;
            }
        };
        row.settings
            .0
            .values
            .insert(("VMUX_DX_BIN").into(), (executable.as_os_str()).into());
        if let Some(binary) = EnvVar::from((&row.settings.0, "TAILWINDCSS_BIN"))
            .0
            .filter(|value| !value.is_empty())
            .map(OsStr::to_owned)
        {
            row.settings.0.values.insert(("TAILWINDCSS").into(), binary);
        } else if let Some(binary) = EnvVar::from((&row.settings.0, "TAILWINDCSS"))
            .0
            .filter(|value| !value.is_empty())
            .map(OsStr::to_owned)
        {
            row.settings
                .0
                .values
                .insert(("TAILWINDCSS_BIN").into(), binary);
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
        let cache = match EnvVar::from((&row.settings.0, "VMUX_CEF_SDK_CACHE")).0 {
            Some(path) if !path.is_empty() => Some(PathBuf::from(path)),
            _ if EnvVar::from((&row.settings.0, "CI")).0 != Some(OsStr::new("true")) => {
                let home = match RequiredEnvVar::try_from((&row.settings.0, "HOME")).map(|v| v.0) {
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
                        EnvVar::from((&row.settings.0, "XDG_CACHE_HOME"))
                            .0
                            .map(Path::new),
                    ))
                    .0,
                )
            }
            _ => None,
        };
        row.settings.0.values.remove(OsStr::new("CEF_PATH"));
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
            row.settings
                .0
                .values
                .insert(("CEF_PATH").into(), (cache.as_os_str()).into());
        }
        if EnvVar::from((&row.settings.0, "VMUX_DISABLE_SCCACHE")).0 == Some(OsStr::new("1")) {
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
            let compiler = EnvVar::from((&row.settings.0, "RUSTC"))
                .0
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
                if !EnvPresent::from((&row.settings.0, name)).0 {
                    row.settings
                        .0
                        .values
                        .insert((name).into(), ("sccache").into());
                }
            }
            if EnvVar::from((&row.settings.0, "CI")).0 != Some(OsStr::new("true"))
                && !EnvPresent::from((&row.settings.0, "RUSTC_WRAPPER")).0
                && EnvVar::from((&row.settings.0, "CARGO_INCREMENTAL")).0 != Some(OsStr::new("1"))
            {
                row.settings
                    .0
                    .values
                    .insert(("RUSTC_WRAPPER").into(), ("sccache").into());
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
        let incremental = CargoIncremental::from((
            &row.settings.0,
            row.request.arguments.first().map(OsString::as_os_str),
        ))
        .0
        .to_owned();
        row.settings
            .0
            .values
            .insert(("CARGO_INCREMENTAL").into(), incremental);
        let program = EnvVar::from((&row.settings.0, "CARGO_BIN"))
            .0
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
        ) && EnvVar::from((&row.settings.0, "CI")).0 != Some(OsStr::new("true"))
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

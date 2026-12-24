use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Cwd, JobWake, OperationState, Order};

use super::{Directory, Original, Phase, ProbeSlot, RequestFilter, RequestRow, Slot, Step};
use crate::debug::jobs::{CreateDirectory, ProbeOutput, ProbeProcess, RunProcess};
use crate::debug::{Facts, Failed, Io, IoWriter};
use crate::execution::Failure;
use crate::tui::progress_feed::ProgressFeed;

pub(super) struct InvocationPlugin;

impl bevy_app::Plugin for InvocationPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (prepare, cache, probe_version, probe_compiler, execute)
                .chain()
                .in_set(Step::Execute),
        );
    }
}

fn prepare(mut requests: Query<RequestRow, RequestFilter>, mut io: IoWriter, wake: Res<JobWake>) {
    for (entity, request, checkout, mut settings, mut phase, _) in &mut requests {
        if *phase != Phase::Start {
            continue;
        }
        io.commands.entity(entity).insert(Original(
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
            .set("VMUX_TARGET_LOCK_OWNER_PID", std::process::id().to_string());
        settings
            .0
            .set("VMUX_BUILD_STORAGE_TARGET", checkout.target.as_os_str());
        settings
            .0
            .set("VMUX_BUILD_STORAGE_ROOT", checkout.root.as_os_str());
        let executable = match std::env::current_exe() {
            Ok(executable) => executable,
            Err(error) => {
                io.commands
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

fn cache(mut requests: Query<RequestRow, RequestFilter>, mut io: IoWriter, wake: Res<JobWake>) {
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
                        io.commands
                            .entity(entity)
                            .insert(Failed(Failure::from_error(error)));
                        continue;
                    }
                };
                Some(
                    crate::platform::CefSdkCacheDir::from((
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
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                CreateDirectory(cache.clone()),
                (),
                false,
            );
            settings.0.set("CEF_PATH", cache.as_os_str());
        }
        if settings.0.get("VMUX_DISABLE_SCCACHE") == Some(OsStr::new("1")) {
            *phase = Phase::Execute;
        } else {
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                ProbeProcess {
                    environment: settings.0.clone(),
                    cwd: checkout.root.clone(),
                    program: "sccache".into(),
                    arguments: vec!["--version".into()],
                },
                (Slot, ProbeSlot),
                false,
            );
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
    mut io: IoWriter,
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
            io.request(
                &mut sequence,
                entity,
                &mut None,
                ProbeProcess {
                    environment: settings.0.clone(),
                    cwd: checkout.root.clone(),
                    program: "sccache".into(),
                    arguments: vec![compiler, "-vV".into()],
                },
                (Slot, ProbeSlot),
                false,
            );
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
    mut io: IoWriter,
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
        io.request(
            &mut sequence,
            entity,
            &mut None,
            RunProcess::new(&settings.0, &checkout.root, program, arguments),
            (),
            false,
        );
        if matches!(
            request
                .arguments
                .first()
                .and_then(|argument| argument.to_str()),
            Some("bench" | "build" | "check" | "clippy" | "doc" | "rustc" | "test")
        ) && settings.0.get("CI") != Some(OsStr::new("true"))
        {
            io.commands.spawn((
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

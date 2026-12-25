use std::ffi::{OsStr, OsString};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;

use super::{Configuration, Phase, RequestFilter, RequestRow, Step};
use vmux_dx::debug::jobs::RunProcess;
use vmux_dx::debug::{Complete, Facts, IoWriter};

pub(super) struct ExecutionPlugin;

impl bevy_app::Plugin for ExecutionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (toolchain, install, fixtures, check, finish)
                .chain()
                .in_set(Step::Execute),
        );
    }
}

fn toolchain(
    mut requests: Query<RequestRow, RequestFilter>,
    configs: Query<&Configuration>,
    mut io: IoWriter,
    wake: Res<JobWake>,
) {
    for (entity, _, checkout, settings, mut phase, mut sequence) in &mut requests {
        if *phase != Phase::Toolchain {
            continue;
        }
        let Ok(configuration) = configs.get(entity) else {
            continue;
        };
        let args = [
            "toolchain",
            "install",
            &configuration.channel,
            "--profile",
            "minimal",
            "--component",
            "rustc-dev,llvm-tools-preview,rustfmt",
            "--no-self-update",
        ]
        .map(OsString::from)
        .to_vec();
        io.request(
            &mut sequence,
            entity,
            &mut None,
            RunProcess::new(
                &settings.0,
                &checkout.root,
                settings
                    .0
                    .get("RUSTUP_BIN")
                    .unwrap_or(OsStr::new("rustup"))
                    .to_owned(),
                args,
            ),
            (),
            false,
        );
        *phase = Phase::Install;
        wake.0.wake_by_ref();
    }
}

fn install(
    mut requests: Query<RequestRow, RequestFilter>,
    facts: Facts,
    configs: Query<&Configuration>,
    mut io: IoWriter,
    wake: Res<JobWake>,
) {
    for (entity, _, checkout, settings, mut phase, mut sequence) in &mut requests {
        if *phase != Phase::Install || facts.pending(entity) {
            continue;
        }
        let Ok(configuration) = configs.get(entity) else {
            continue;
        };
        let tools = vmux_dx::repository::CheckoutToolsRoot::from((checkout, &settings.0)).0;
        let args = vec![
            format!("+{}", configuration.channel).into(),
            "install".into(),
            "cargo-dylint".into(),
            "dylint-link".into(),
            "--version".into(),
            configuration.version.clone().into(),
            "--locked".into(),
            "--root".into(),
            tools.join(".vmux/dylint").into_os_string(),
            "--target-dir".into(),
            tools.join(".vmux/dylint-cargo").into_os_string(),
        ];
        io.request(
            &mut sequence,
            entity,
            &mut None,
            RunProcess::new(
                &settings.0,
                &checkout.root,
                settings
                    .0
                    .get("CARGO_BIN")
                    .unwrap_or(OsStr::new("cargo"))
                    .to_owned(),
                args,
            ),
            (),
            false,
        );
        *phase = Phase::Fixtures;
        wake.0.wake_by_ref();
    }
}

fn fixtures(
    mut requests: Query<RequestRow, RequestFilter>,
    facts: Facts,
    configs: Query<&Configuration>,
    mut io: IoWriter,
    wake: Res<JobWake>,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if *phase != Phase::Fixtures || facts.pending(entity) {
            continue;
        }
        let Ok(configuration) = configs.get(entity) else {
            continue;
        };
        let Some(relative) = vmux_dx::project_config::DxProjectConfig::load(&checkout.root)
            .ok()
            .and_then(|config| config.lint.dylint_path)
        else {
            *phase = Phase::Done;
            wake.0.wake_by_ref();
            continue;
        };
        if request.fixtures {
            let args = vec![
                format!("+{}", configuration.channel).into(),
                "test".into(),
                "--locked".into(),
                "--lib".into(),
            ];
            io.request(
                &mut sequence,
                entity,
                &mut None,
                RunProcess::new(
                    &settings.0,
                    &checkout.root.join(&relative),
                    settings
                        .0
                        .get("CARGO_BIN")
                        .unwrap_or(OsStr::new("cargo"))
                        .to_owned(),
                    args,
                ),
                (),
                false,
            );
        }
        *phase = Phase::Check;
        wake.0.wake_by_ref();
    }
}

fn check(
    mut requests: Query<RequestRow, RequestFilter>,
    facts: Facts,
    configs: Query<&Configuration>,
    mut io: IoWriter,
    wake: Res<JobWake>,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if *phase != Phase::Check || facts.pending(entity) {
            continue;
        }
        let Ok(configuration) = configs.get(entity) else {
            continue;
        };
        let Some(relative) = vmux_dx::project_config::DxProjectConfig::load(&checkout.root)
            .ok()
            .and_then(|config| config.lint.dylint_path)
        else {
            *phase = Phase::Done;
            wake.0.wake_by_ref();
            continue;
        };
        if let Some(arguments) = &request.arguments {
            let mut args = vec![
                format!("+{}", configuration.channel).into(),
                "dylint".into(),
                "--path".into(),
                checkout.root.join(&relative).into_os_string(),
                "--".into(),
            ];
            if arguments.is_empty() {
                args.extend(["--locked", "--workspace", "--all-targets"].map(OsString::from));
            } else {
                args.extend(arguments.iter().cloned());
            }
            io.request(
                &mut sequence,
                entity,
                &mut None,
                RunProcess::new(
                    &settings.0,
                    &checkout.root,
                    settings
                        .0
                        .get("CARGO_BIN")
                        .unwrap_or(OsStr::new("cargo"))
                        .to_owned(),
                    args,
                ),
                (),
                false,
            );
        }
        *phase = Phase::Done;
        wake.0.wake_by_ref();
    }
}

fn finish(mut requests: Query<RequestRow, RequestFilter>, facts: Facts, mut io: IoWriter) {
    for (entity, _, _, _, phase, _) in &mut requests {
        if *phase == Phase::Done && !facts.pending(entity) {
            io.commands.entity(entity).insert(Complete);
        }
    }
}

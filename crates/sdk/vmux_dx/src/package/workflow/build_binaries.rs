use super::Binaries;
use super::DecideStep;
use super::Scope;
use super::queries::{CaptureRequest, IoRequest};
use super::state::CargoPhase;
use super::state::CargoPreparation;
use super::state::Optional;
use super::state::Owner;
use super::state::Phase;
use super::state::Purpose;
use super::state::PurposeKind;
use super::state::Received;
use crate::Settings;
use crate::environment::{CargoIncremental, EnvPresent, EnvVar, RequiredEnvVar};
use crate::execution::Failure;
use crate::repository::Checkout;
use crate::storage_runtime::jobs::Capture;
use crate::storage_runtime::jobs::ToolOutput;
use crate::tooling::jobs::CreateDirectory;
use crate::{CheckoutSettings, CheckoutSettingsItem};
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::env;
use std::ffi::OsStr;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process;

pub(super) struct BuildBinariesPlugin;

impl bevy_app::Plugin for BuildBinariesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                (prepare_cargo, probe_cargo, configure_cargo).chain(),
                compile,
            )
                .chain()
                .in_set(DecideStep::Compile),
        );
    }
}

fn prepare_cargo(
    requests: Query<
        (Entity, &Scope),
        (
            Or<(With<super::Desktop>, With<Binaries>)>,
            Without<CargoPhase>,
        ),
    >,
    mut contexts: Query<(&Checkout, &mut Settings)>,
    mut commands: Commands,
) {
    for (entity, scope) in &requests {
        let Ok((checkout, mut settings)) = contexts.get_mut(scope.context) else {
            continue;
        };
        let result = (|| -> crate::Result<Option<PathBuf>> {
            settings.0.values.insert(
                ("VMUX_TARGET_LOCK_TARGET").into(),
                (checkout.target.as_os_str()).into(),
            );
            settings.0.values.insert(
                ("VMUX_TARGET_LOCK_OWNER_PID").into(),
                (process::id().to_string()).into(),
            );
            settings.0.values.insert(
                ("VMUX_BUILD_STORAGE_TARGET").into(),
                (checkout.target.as_os_str()).into(),
            );
            settings.0.values.insert(
                ("VMUX_BUILD_STORAGE_ROOT").into(),
                (checkout.root.as_os_str()).into(),
            );
            settings.0.values.insert(
                ("VMUX_DX_BIN").into(),
                (env::current_exe()?.as_os_str()).into(),
            );
            if let Some(binary) = EnvVar::from((&settings.0, "TAILWINDCSS_BIN"))
                .0
                .filter(|value| !value.is_empty())
                .map(OsStr::to_owned)
            {
                settings.0.values.insert(("TAILWINDCSS").into(), binary);
            } else if let Some(binary) = EnvVar::from((&settings.0, "TAILWINDCSS"))
                .0
                .filter(|value| !value.is_empty())
                .map(OsStr::to_owned)
            {
                settings.0.values.insert(("TAILWINDCSS_BIN").into(), binary);
            }
            let cache = if let Some(path) = EnvVar::from((&settings.0, "VMUX_CEF_SDK_CACHE"))
                .0
                .filter(|path| !path.is_empty())
            {
                Some(PathBuf::from(path))
            } else if EnvVar::from((&settings.0, "CI")).0 != Some(OsStr::new("true")) {
                let home =
                    PathBuf::from(RequiredEnvVar::try_from((&settings.0, "HOME")).map(|v| v.0)?);
                Some(
                    crate::platform::CefSdkCacheDir::from((
                        home.as_path(),
                        EnvVar::from((&settings.0, "XDG_CACHE_HOME"))
                            .0
                            .map(Path::new),
                    ))
                    .0,
                )
            } else {
                None
            };
            settings.0.values.remove(OsStr::new("CEF_PATH"));
            if let Some(cache) = &cache {
                settings
                    .0
                    .values
                    .insert(("CEF_PATH").into(), (cache.as_os_str()).into());
            }
            Ok(cache)
        })();
        match result {
            Ok(Some(cache)) => {
                commands.spawn(IoRequest::from((
                    entity,
                    Purpose::from(PurposeKind::CargoCache),
                    CreateDirectory(cache),
                )));
            }
            Ok(None) => {}
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(super::state::Failed(Failure::from(error)));
                continue;
            }
        }
        commands.entity(entity).insert(CargoPreparation);
    }
}

fn probe_cargo(
    mut requests: Query<
        (Entity, &Scope, &mut CargoPhase),
        (
            With<CargoPreparation>,
            Without<super::state::Failed>,
            Without<super::state::Complete>,
        ),
    >,
    contexts: Query<CheckoutSettings>,
    pending: Query<&Owner, super::queries::PendingFilter>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase) in &mut requests {
        if *phase != CargoPhase::Cache || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let Ok(CheckoutSettingsItem { checkout, settings }) = contexts.get(scope.context) else {
            continue;
        };
        if EnvVar::from((&settings.0, "VMUX_DISABLE_SCCACHE")).0 == Some(OsStr::new("1")) {
            *phase = CargoPhase::Ready;
            continue;
        };
        let receipt = commands
            .spawn(CaptureRequest::from((
                entity,
                Purpose::from(PurposeKind::CargoProbe),
                checkout,
                settings,
                "sccache",
                vec!["--version".into()],
            )))
            .id();
        commands.entity(receipt).insert(Optional);
        *phase = CargoPhase::Version;
    }
}

fn configure_cargo(
    mut requests: Query<
        (Entity, &Scope, &mut CargoPhase),
        (
            With<CargoPreparation>,
            Without<super::state::Failed>,
            Without<super::state::Complete>,
        ),
    >,
    mut contexts: Query<(&Checkout, &mut Settings)>,
    outputs: Query<(Entity, &Owner, &Purpose, &ToolOutput), With<Received>>,
    replies: Query<(Entity, &Owner, &Purpose), With<Received>>,
    pending: Query<&Owner, super::queries::PendingFilter>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase) in &mut requests {
        if !matches!(*phase, CargoPhase::Version | CargoPhase::Compiler)
            || pending.iter().any(|owner| owner.0 == entity)
        {
            continue;
        };
        let Ok((checkout, mut settings)) = contexts.get_mut(scope.context) else {
            continue;
        };
        let mut success = false;
        for (_, owner, purpose, output) in &outputs {
            if owner.0 == entity
                && (purpose.kind == PurposeKind::CargoProbe && purpose.entity.is_none())
            {
                success = output.0.status.success();
            }
        }
        for (receipt, owner, purpose) in &replies {
            if owner.0 == entity
                && (purpose.kind == PurposeKind::CargoProbe && purpose.entity.is_none())
            {
                commands.entity(receipt).despawn();
            }
        }
        if *phase == CargoPhase::Version && success {
            let compiler = EnvVar::from((&settings.0, "RUSTC"))
                .0
                .unwrap_or(OsStr::new("rustc"))
                .to_owned();
            let receipt = commands
                .spawn(CaptureRequest::from((
                    entity,
                    Purpose::from(PurposeKind::CargoProbe),
                    checkout,
                    &*settings,
                    "sccache",
                    vec![compiler, "-vV".into()],
                )))
                .id();
            commands.entity(receipt).insert(Optional);
            *phase = CargoPhase::Compiler;
        } else {
            if success {
                for name in ["CMAKE_C_COMPILER_LAUNCHER", "CMAKE_CXX_COMPILER_LAUNCHER"] {
                    if !EnvPresent::from((&settings.0, name)).0 {
                        settings.0.values.insert((name).into(), ("sccache").into());
                    }
                }
                if EnvVar::from((&settings.0, "CI")).0 != Some(OsStr::new("true"))
                    && !EnvPresent::from((&settings.0, "RUSTC_WRAPPER")).0
                {
                    settings
                        .0
                        .values
                        .insert(("RUSTC_WRAPPER").into(), ("sccache").into());
                }
            }
            *phase = CargoPhase::Ready;
        }
    }
}

fn compile(
    mut requests: Query<(Entity, &Scope, &mut Phase), super::queries::ActiveRequest>,
    cargo: Query<&CargoPhase>,
    binaries: Query<(), With<Binaries>>,
    contexts: Query<CheckoutSettings>,
    outputs: Query<(Entity, &Owner, &Purpose, &ToolOutput), With<Received>>,
    pending: Query<&Owner, super::queries::PendingFilter>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase) in &mut requests {
        if !cargo
            .get(entity)
            .is_ok_and(|phase| *phase == CargoPhase::Ready)
            || !binaries.contains(entity)
            || pending.iter().any(|owner| owner.0 == entity)
        {
            continue;
        }
        for (receipt, owner, purpose, output) in &outputs {
            if owner.0 == entity
                && (purpose.kind == PurposeKind::Compile && purpose.entity.is_none())
            {
                if !output.0.status.success() {
                    commands
                        .entity(entity)
                        .insert(super::state::Failed(Failure::from(output.0.status)));
                    commands.entity(receipt).despawn();
                    *phase = Phase::Done;
                    continue;
                }
                *phase = match *phase {
                    Phase::Cli => Phase::Vm,
                    Phase::Vm => Phase::Desktop,
                    Phase::Desktop => Phase::ServiceBuild,
                    Phase::ServiceBuild => Phase::Helper,
                    Phase::Helper => Phase::Web,
                    value => value,
                };
                commands.entity(receipt).despawn();
            }
        }
        let Ok(CheckoutSettingsItem { checkout, settings }) = contexts.get(scope.context) else {
            continue;
        };
        let config = match crate::project_config::DxProjectConfig::try_from(&checkout.root) {
            Ok(config) => config,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(super::state::Failed(Failure::from(error)));
                continue;
            }
        };
        let mut environment = settings.0.clone();
        let Some(base_arguments) = super::state::CompileArguments::from((*phase, &config)).0 else {
            continue;
        };
        if *phase == Phase::Start {
            *phase = Phase::Cli;
        }
        let mut arguments = base_arguments
            .into_iter()
            .map(OsString::from)
            .collect::<Vec<_>>();
        if *phase == Phase::Desktop {
            let release_feature = config
                .targets
                .desktop
                .as_ref()
                .and_then(|desktop| desktop.release_feature.as_deref())
                .unwrap_or("package");
            if let Some(features) = EnvVar::from((&environment, "VMUX_DESKTOP_FEATURE_SET")).0 {
                arguments.extend([
                    "--no-default-features".into(),
                    "--features".into(),
                    format!("{release_feature},{}", features.to_string_lossy()).into(),
                ]);
            } else {
                arguments.extend([
                    "--features".into(),
                    format!("{}/{release_feature}", <(&str, &str)>::from(&config).0).into(),
                ]);
            }
        }
        environment.values.insert(
            "CARGO_INCREMENTAL".into(),
            CargoIncremental::from((&settings.0, Some(OsStr::new("build"))))
                .0
                .into(),
        );
        let program = EnvVar::from((&environment, "CARGO_BIN"))
            .0
            .unwrap_or(OsStr::new("cargo"))
            .to_owned();
        commands.spawn(IoRequest::from((
            entity,
            Purpose::from(PurposeKind::Compile),
            Capture {
                environment,
                directory: checkout.root.clone(),
                program,
                arguments,
            },
        )));
    }
}

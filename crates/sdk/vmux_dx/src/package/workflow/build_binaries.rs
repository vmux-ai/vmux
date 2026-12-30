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
            settings
                .0
                .set("VMUX_DX_BIN", env::current_exe()?.as_os_str());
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
            let cache = if let Some(path) = settings
                .0
                .get("VMUX_CEF_SDK_CACHE")
                .filter(|path| !path.is_empty())
            {
                Some(PathBuf::from(path))
            } else if settings.0.get("CI") != Some(OsStr::new("true")) {
                let home = PathBuf::from(settings.0.required("HOME")?);
                Some(
                    crate::platform::CefSdkCacheDir::from((
                        home.as_path(),
                        settings.0.get("XDG_CACHE_HOME").map(Path::new),
                    ))
                    .0,
                )
            } else {
                None
            };
            settings.0.remove("CEF_PATH");
            if let Some(cache) = &cache {
                settings.0.set("CEF_PATH", cache.as_os_str());
            }
            Ok(cache)
        })();
        match result {
            Ok(Some(cache)) => {
                commands.spawn(IoRequest::from((
                    entity,
                    Purpose::new(PurposeKind::CargoCache),
                    CreateDirectory(cache),
                )));
            }
            Ok(None) => {}
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(super::state::Failed(Failure::from_error(error)));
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
        if settings.0.get("VMUX_DISABLE_SCCACHE") == Some(OsStr::new("1")) {
            *phase = CargoPhase::Ready;
            continue;
        };
        let receipt = commands
            .spawn(CaptureRequest::from((
                entity,
                Purpose::new(PurposeKind::CargoProbe),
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
            let compiler = settings
                .0
                .get("RUSTC")
                .unwrap_or(OsStr::new("rustc"))
                .to_owned();
            let receipt = commands
                .spawn(CaptureRequest::from((
                    entity,
                    Purpose::new(PurposeKind::CargoProbe),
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
                    if !settings.0.present(name) {
                        settings.0.set(name, "sccache");
                    }
                }
                if settings.0.get("CI") != Some(OsStr::new("true"))
                    && !settings.0.present("RUSTC_WRAPPER")
                {
                    settings.0.set("RUSTC_WRAPPER", "sccache");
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
                        .insert(super::state::Failed(Failure::status(output.0.status)));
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
        let config = match crate::project_config::DxProjectConfig::load(&checkout.root) {
            Ok(config) => config,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(super::state::Failed(Failure::from_error(error)));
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
            if let Some(features) = environment.get("VMUX_DESKTOP_FEATURE_SET") {
                arguments.extend([
                    "--no-default-features".into(),
                    "--features".into(),
                    format!("{release_feature},{}", features.to_string_lossy()).into(),
                ]);
            } else {
                arguments.extend([
                    "--features".into(),
                    format!(
                        "{}/{release_feature}",
                        config.targets.desktop_package(&config.project.name)
                    )
                    .into(),
                ]);
            }
        }
        environment.set(
            "CARGO_INCREMENTAL",
            settings.0.incremental(Some(OsStr::new("build"))),
        );
        let program = environment
            .get("CARGO_BIN")
            .unwrap_or(OsStr::new("cargo"))
            .to_owned();
        commands.spawn(IoRequest::from((
            entity,
            Purpose::new(PurposeKind::Compile),
            Capture {
                environment,
                directory: checkout.root.clone(),
                program,
                arguments,
            },
        )));
    }
}

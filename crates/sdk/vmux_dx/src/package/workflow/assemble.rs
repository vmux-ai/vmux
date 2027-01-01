use super::Bundle;
use super::DecideStep;
use super::Desktop;
use super::Fast;
use super::GuardRef;
use super::Keychain;
use super::Manifest;
use super::Scope;
use super::Staging;
use super::Title;
use super::Version;
use super::queries::{CaptureRequest, IoRequest, WriteRequest};
use super::state::Arguments;
use super::state::Owner;
use super::state::Phase;
use super::state::Purpose;
use super::state::PurposeKind;
use crate::Settings;
use crate::environment::{EnvVar, RequiredEnvVar};
use crate::execution::Failure;
use crate::package::storage::package_jobs::Hash;
use crate::product::ProductMetadata;
use crate::repository::Checkout;
use crate::storage_runtime::jobs::FileBytes;
use crate::storage_runtime::jobs::Inspect;
use crate::storage_runtime::jobs::ReadFile;
use crate::{CheckoutSettings, CheckoutSettingsItem};
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::ffi::OsStr;
use std::ffi::OsString;
use std::io::Cursor;

pub(super) struct AssemblePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum AssemblePhase {
    Packager,
    Postprocess,
}

impl bevy_app::Plugin for AssemblePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (AssemblePhase::Packager, AssemblePhase::Postprocess)
                .chain()
                .in_set(DecideStep::Assemble),
        )
        .add_systems(
            Update,
            (execute_packager, run_packager)
                .chain()
                .in_set(AssemblePhase::Packager),
        )
        .add_systems(
            Update,
            (title_desktop, postprocess_desktop, inspect_desktop)
                .chain()
                .in_set(AssemblePhase::Postprocess),
        );
    }
}

fn execute_packager(
    requests: Query<
        (
            Entity,
            &Scope,
            &Phase,
            &Desktop,
            Option<&Fast>,
            &Manifest,
            &Version,
            &Name,
            &Staging,
            &Bundle,
            Option<&GuardRef>,
        ),
        (super::queries::ActiveRequest, Without<Arguments>),
    >,
    keychains: Query<&Keychain>,
    mut contexts: Query<(&Checkout, &mut Settings)>,
    mut commands: Commands,
) {
    for (
        entity,
        scope,
        phase,
        desktop,
        fast,
        manifest,
        version,
        name,
        staging,
        bundle,
        guard_ref,
    ) in &requests
    {
        if *phase != Phase::Packager {
            continue;
        };
        let Ok((checkout, mut settings)) = contexts.get_mut(scope.context) else {
            continue;
        };
        let result = (|| -> crate::Result<Vec<OsString>> {
            let project = crate::project_config::DxProjectConfig::try_from(&checkout.root)?;
            let product = ProductMetadata::try_from((&settings.0, &checkout.root))?;
            let mut config = super::PackagerConfig::try_from((manifest, &product))?.0;
            config["name"] = <(&str, &str)>::from(&project).0.into();
            config["product-name"] = name.as_str().into();
            config["identifier"] = RequiredEnvVar::try_from((&settings.0, "VMUX_BUNDLE_ID"))
                .map(|v| v.0)?
                .to_string_lossy()
                .into_owned()
                .into();
            config["version"] = version.0.clone().into();
            config["out-dir"] = staging.0.path.to_string_lossy().into_owned().into();
            config["binaries-dir"] =
                crate::repository::CheckoutDirectory::from((checkout, "release"))
                    .0
                    .to_string_lossy()
                    .into_owned()
                    .into();
            settings
                .0
                .values
                .insert(("VMUX_APP_BUNDLE").into(), (bundle.0.as_os_str()).into());
            settings
                .0
                .values
                .insert(("APP_BUNDLE").into(), (bundle.0.as_os_str()).into());
            if let Some(keychain) = guard_ref.and_then(|reference| keychains.get(reference.0).ok())
            {
                settings.0.values.insert(
                    ("CODESIGN_KEYCHAIN").into(),
                    (keychain.0.as_os_str()).into(),
                );
            }
            let mut arguments = vec![
                "packager".into(),
                "--config".into(),
                serde_json::to_string(&config)?.into(),
            ];
            if let Some(target) = EnvVar::from((&settings.0, "CARGO_BUILD_TARGET")).0 {
                arguments.extend(["--target".into(), target.to_owned()]);
            }
            if desktop.profile == "local" || fast.is_some_and(|fast| fast.0) {
                arguments.extend(["--formats".into(), "app".into()]);
            }
            Ok(arguments)
        })();
        match result {
            Ok(arguments) => {
                commands.entity(entity).insert(Arguments(arguments));
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(super::state::Failed(Failure::from(error)));
            }
        }
    }
}

fn run_packager(
    mut requests: Query<(Entity, &Scope, &mut Phase), super::queries::ActiveRequest>,
    prepared: Query<&Arguments>,
    contexts: Query<CheckoutSettings>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase) in &mut requests {
        if *phase != Phase::Packager {
            continue;
        }
        let Ok(arguments) = prepared.get(entity) else {
            continue;
        };
        let Ok(CheckoutSettingsItem { checkout, settings }) = contexts.get(scope.context) else {
            continue;
        };
        commands.spawn(CaptureRequest::from((
            entity,
            Purpose::from(PurposeKind::Packager),
            checkout,
            settings,
            EnvVar::from((&settings.0, "CARGO_BIN"))
                .0
                .unwrap_or(OsStr::new("cargo"))
                .to_owned(),
            arguments.0.clone(),
        )));
        *phase = Phase::Packaged;
    }
}

fn title_desktop(
    mut requests: Query<(Entity, &Scope, &mut Phase), super::queries::ActiveRequest>,
    bundles: Query<&Bundle>,
    titles: Query<&Title>,
    files: Query<(Entity, &Owner, &Purpose, &FileBytes), With<super::state::Received>>,
    pending: Query<&Owner, super::queries::PendingFilter>,
    mut commands: Commands,
) {
    for (entity, _, mut phase) in &mut requests {
        if !matches!(*phase, Phase::Packaged | Phase::Title)
            || pending.iter().any(|owner| owner.0 == entity)
        {
            continue;
        };
        let Ok(bundle) = bundles.get(entity) else {
            continue;
        };
        if *phase == Phase::Packaged {
            commands.spawn(IoRequest::from((
                entity,
                Purpose::from(PurposeKind::AppPlist),
                ReadFile(bundle.0.join("Contents/Info.plist")),
            )));
            *phase = Phase::Title;
            continue;
        }
        let Ok(title) = titles.get(entity) else {
            continue;
        };
        for (receipt, owner, purpose, bytes) in &files {
            if owner.0 != entity
                || !(purpose.kind == PurposeKind::AppPlist && purpose.entity.is_none())
            {
                continue;
            };
            let result = (|| -> crate::Result<Vec<u8>> {
                let mut value = plist::Value::from_reader(Cursor::new(&bytes.0))?;
                let dictionary = value
                    .as_dictionary_mut()
                    .ok_or("Invalid application plist")?;
                for key in ["CFBundleName", "CFBundleDisplayName"] {
                    dictionary.insert(key.into(), plist::Value::String(title.0.clone()));
                }
                let mut bytes = Vec::new();
                value.to_writer_xml(&mut bytes)?;
                Ok(bytes)
            })();
            match result {
                Ok(bytes) => {
                    commands.spawn(WriteRequest::from((
                        entity,
                        bundle.0.join("Contents/Info.plist"),
                        bytes,
                    )));
                    *phase = Phase::Postprocess;
                }
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(super::state::Failed(Failure::from(error)));
                }
            }
            commands.entity(receipt).despawn();
        }
    }
}

fn postprocess_desktop(
    mut requests: Query<(Entity, &Scope, &mut Phase), super::queries::ActiveRequest>,
    desktops: Query<&Desktop>,
    fast: Query<&Fast>,
    contexts: Query<CheckoutSettings>,
    pending: Query<&Owner, super::queries::PendingFilter>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase) in &mut requests {
        if *phase != Phase::Postprocess || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let (Ok(desktop), Ok(CheckoutSettingsItem { checkout, settings })) =
            (desktops.get(entity), contexts.get(scope.context))
        else {
            continue;
        };
        if desktop.profile == "local" || fast.get(entity).is_ok_and(|fast| fast.0) {
            let program = match RequiredEnvVar::try_from((&settings.0, "VMUX_DX_BIN")).map(|v| v.0)
            {
                Ok(program) => program.to_owned(),
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(super::state::Failed(Failure::from(error)));
                    continue;
                }
            };
            commands.spawn(CaptureRequest::from((
                entity,
                Purpose::from(PurposeKind::Postprocess),
                checkout,
                settings,
                program,
                vec!["internal".into(), "finalize-package".into()],
            )));
        }
        *phase = Phase::InspectBundle;
    }
}

fn inspect_desktop(
    mut requests: Query<(Entity, &Scope, &mut Phase), super::queries::ActiveRequest>,
    contexts: Query<CheckoutSettings>,
    bundles: Query<&Bundle>,
    pending: Query<&Owner, super::queries::PendingFilter>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase) in &mut requests {
        if *phase != Phase::InspectBundle || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let (Ok(CheckoutSettingsItem { checkout, settings }), Ok(bundle)) =
            (contexts.get(scope.context), bundles.get(entity))
        else {
            continue;
        };
        let project = match crate::project_config::DxProjectConfig::try_from(&checkout.root) {
            Ok(project) => project,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(super::state::Failed(Failure::from(error)));
                continue;
            }
        };
        let product = match ProductMetadata::try_from((&settings.0, &checkout.root)) {
            Ok(product) => product,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(super::state::Failed(Failure::from(error)));
                continue;
            }
        };
        let desktop_bin = <(&str, &str)>::from(&project).1;
        let cli_bin = project
            .targets
            .cli
            .as_ref()
            .map_or("vmux", |cli| cli.bin.as_str());
        let app_icon = project
            .packaging
            .as_ref()
            .and_then(|pkg| pkg.app_icon_name.as_deref())
            .unwrap_or("App.icns");
        let service_bundle = &product["VMUX_HOST_SERVICE_BUNDLE"];
        let service_name = &product["VMUX_HOST_SERVICE_NAME"];
        let agent_plist = &product["VMUX_HOST_AGENT_PLIST"];
        let mut required = vec![
            format!("Contents/MacOS/{desktop_bin}"),
            "Contents/Info.plist".into(),
            format!("Contents/Resources/{app_icon}"),
            "Contents/Resources/crash_reporter.cfg".into(),
            format!("Contents/Library/LoginItems/{service_bundle}/Contents/MacOS/{service_name}"),
            format!("Contents/Library/LoginItems/{service_bundle}/Contents/Resources/{app_icon}"),
            format!("Contents/Library/LaunchAgents/{agent_plist}"),
        ];
        if let Some(desktop) = project.targets.desktop.as_ref() {
            required.extend(
                desktop
                    .helpers
                    .iter()
                    .map(|helper| format!("Contents/MacOS/{}", helper.bin)),
            );
        }
        if let Some(cef) = project.packaging.as_ref().and_then(|pkg| pkg.cef.as_ref()) {
            required.extend(cef.required_helpers.iter().cloned());
            for path in &cef.forbidden_entries {
                commands.spawn(IoRequest::from((
                    entity,
                    Purpose::from(PurposeKind::BundleForbidden),
                    Inspect(bundle.0.join(path)),
                )));
            }
        }
        for path in required {
            commands.spawn(IoRequest::from((
                entity,
                Purpose::from(PurposeKind::BundleRequired),
                Inspect(bundle.0.join(path)),
            )));
        }
        commands.spawn(IoRequest::from((
            entity,
            Purpose::from(PurposeKind::BundleLaunch),
            ReadFile(
                bundle
                    .0
                    .join("Contents/Library/LaunchAgents")
                    .join(agent_plist),
            ),
        )));
        commands.spawn(IoRequest::from((
            entity,
            Purpose::from(PurposeKind::CliHash),
            Hash(bundle.0.join("Contents/MacOS").join(cli_bin)),
        )));
        commands.spawn(IoRequest::from((
            entity,
            Purpose::from(PurposeKind::DesktopHash),
            Hash(bundle.0.join("Contents/MacOS").join(desktop_bin)),
        )));
        *phase = Phase::VerifyBundle;
    }
}

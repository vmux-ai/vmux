use super::Bundle;
use super::DecideStep;
use super::Scope;
use super::queries::{
    ActiveRequest, CaptureRequest, CopyRequest, IoRequest, PendingFilter, WriteRequest,
};
use super::state::Owner;
use super::state::Phase;
use super::state::Purpose;
use super::state::PurposeKind;
use super::state::Received;
use crate::environment::{EnvVar, RequiredEnvVar};
use crate::execution::Failure;
use crate::product::ProductMetadata;
use crate::storage_runtime::jobs::FileBytes;
use crate::storage_runtime::jobs::Inspect;
use crate::storage_runtime::jobs::PathMetadata;
use crate::storage_runtime::jobs::ReadFile;
use crate::{CheckoutSettings, CheckoutSettingsItem};
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::error::Error;
use std::ffi::OsStr;
use std::io::Cursor;
use std::path::PathBuf;

pub(super) struct HelperAppPlugin;

impl bevy_app::Plugin for HelperAppPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (resources, embed_service, remove_service, configure_service)
                .chain()
                .in_set(DecideStep::HelperApp),
        );
    }
}

fn resources(
    mut requests: Query<(Entity, &Scope, &mut Phase), ActiveRequest>,
    contexts: Query<CheckoutSettings>,
    bundles: Query<&Bundle>,
    pending: Query<&Owner, PendingFilter>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase) in &mut requests {
        if *phase != Phase::Resources || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let (Ok(CheckoutSettingsItem { checkout, settings }), Ok(bundle)) =
            (contexts.get(scope.context), bundles.get(entity))
        else {
            continue;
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
        let destination = bundle.0.join("Contents/Resources");
        for (source, destination) in [
            (
                PathBuf::from(&product["VMUX_HOST_ICON"]),
                destination.join("Vmux.icns"),
            ),
            (
                PathBuf::from(&product["VMUX_HOST_TRAY_ICON"]),
                destination.join("tray.png"),
            ),
            (
                checkout.root.join("packaging/macos/crash_reporter.cfg"),
                destination.join("crash_reporter.cfg"),
            ),
        ] {
            commands.spawn(CopyRequest::from((entity, source, destination)));
        }
        *phase = Phase::Service;
    }
}

fn embed_service(
    mut requests: Query<(Entity, &Scope, &mut Phase), ActiveRequest>,
    contexts: Query<CheckoutSettings>,
    bundles: Query<&Bundle>,
    pending: Query<&Owner, PendingFilter>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase) in &mut requests {
        if *phase != Phase::Service || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let (Ok(CheckoutSettingsItem { checkout, settings }), Ok(bundle)) =
            (contexts.get(scope.context), bundles.get(entity))
        else {
            continue;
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
        let source = bundle
            .0
            .join("Contents/MacOS")
            .join(&product["VMUX_HOST_SERVICE_NAME"]);
        commands.spawn(IoRequest::from((
            entity,
            Purpose::from(PurposeKind::Service),
            Inspect(source),
        )));
        commands.spawn(IoRequest::from((
            entity,
            Purpose::from(PurposeKind::Launch),
            ReadFile(checkout.root.join("packaging/macos/ai.vmux.service.plist")),
        )));
        *phase = Phase::ServiceCopy;
    }
}

fn remove_service(
    mut requests: Query<(Entity, &Scope, &mut Phase), ActiveRequest>,
    contexts: Query<CheckoutSettings>,
    bundles: Query<&Bundle>,
    metadata: Query<(Entity, &Owner, &Purpose, &PathMetadata), With<Received>>,
    pending: Query<&Owner, PendingFilter>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase) in &mut requests {
        if *phase != Phase::ServiceCopy || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let (Ok(CheckoutSettingsItem { checkout, settings }), Ok(bundle)) =
            (contexts.get(scope.context), bundles.get(entity))
        else {
            continue;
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
        let source = bundle
            .0
            .join("Contents/MacOS")
            .join(&product["VMUX_HOST_SERVICE_NAME"]);
        let destination = bundle
            .0
            .join("Contents/Library/LoginItems")
            .join(&product["VMUX_HOST_SERVICE_BUNDLE"])
            .join("Contents/MacOS")
            .join(&product["VMUX_HOST_SERVICE_NAME"]);
        let mut inspected = false;
        for (receipt, owner, purpose, metadata) in &metadata {
            if owner.0 != entity
                || !(purpose.kind == PurposeKind::Service && purpose.entity.is_none())
            {
                continue;
            };
            inspected = true;
            if metadata
                .0
                .as_ref()
                .is_some_and(|metadata| metadata.is_file())
            {
                commands.spawn(CopyRequest::from((
                    entity,
                    source.clone(),
                    destination.clone(),
                )));
                commands.entity(entity).insert(RemoveService);
            } else {
                commands.spawn(IoRequest::from((
                    entity,
                    Purpose::from(PurposeKind::Required),
                    Inspect(destination.clone()),
                )));
            }
            commands.entity(receipt).despawn();
        }
        if inspected {
            *phase = Phase::ServiceConfig
        };
    }
}

#[derive(Component)]
struct RemoveService;

fn configure_service(
    mut requests: Query<(Entity, &Scope, &mut Phase, &Bundle, Has<RemoveService>), ActiveRequest>,
    files: Query<(Entity, &Owner, &Purpose, &FileBytes), With<Received>>,
    metadata: Query<(Entity, &Owner, &Purpose, &PathMetadata), With<Received>>,
    pending: Query<&Owner, PendingFilter>,
    contexts: Query<CheckoutSettings>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase, bundle, remove_service) in &mut requests {
        if *phase != Phase::ServiceConfig || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        }
        let Ok(CheckoutSettingsItem { checkout, settings }) = contexts.get(scope.context) else {
            continue;
        };
        let result = (|| -> crate::Result<()> {
            let product = ProductMetadata::try_from((&settings.0, &checkout.root))?;
            let service = bundle
                .0
                .join("Contents/Library/LoginItems")
                .join(&product["VMUX_HOST_SERVICE_BUNDLE"])
                .join("Contents");
            if remove_service {
                commands.spawn(CaptureRequest::from((
                    entity,
                    checkout,
                    settings,
                    bundle
                        .0
                        .join("Contents/MacOS")
                        .join(&product["VMUX_HOST_SERVICE_NAME"]),
                )));
            }
            for (receipt, owner, purpose, metadata) in &metadata {
                if owner.0 == entity
                    && purpose.kind == PurposeKind::Required
                    && purpose.entity.is_none()
                {
                    if !metadata.0.as_ref().is_some_and(|m| m.is_file()) {
                        return Err("Missing packaged service executable".into());
                    }
                    commands.entity(receipt).despawn();
                }
            }
            let mut prepared = false;
            for (receipt, owner, purpose, bytes) in &files {
                if owner.0 != entity
                    || purpose.kind != PurposeKind::Launch
                    || purpose.entity.is_some()
                {
                    continue;
                }
                let ServicePlistTemplate { info, launch } =
                    ServicePlistTemplate::try_from((bytes.0.as_slice(), &settings.0, &product))?;
                commands.spawn(WriteRequest::from((
                    entity,
                    service.join("Info.plist"),
                    info,
                )));
                commands.spawn(CopyRequest::from((
                    entity,
                    PathBuf::from(&product["VMUX_HOST_ICON"]),
                    service.join("Resources/Vmux.icns"),
                )));
                commands.spawn(WriteRequest::from((
                    entity,
                    bundle
                        .0
                        .join("Contents/Library/LaunchAgents")
                        .join(&product["VMUX_HOST_AGENT_PLIST"]),
                    launch,
                )));
                commands.entity(receipt).despawn();
                prepared = true;
            }
            if !prepared {
                return Err("Missing service launch configuration".into());
            }
            Ok(())
        })();
        if let Err(error) = result {
            commands
                .entity(entity)
                .insert(super::state::Failed(Failure::from(error)));
            continue;
        };
        *phase = Phase::SignScan;
    }
}

struct ServicePlistTemplate {
    info: Vec<u8>,
    launch: Vec<u8>,
}

impl TryFrom<(&[u8], &crate::environment::Environment, &ProductMetadata)> for ServicePlistTemplate {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (template, environment, product): (
            &[u8],
            &crate::environment::Environment,
            &ProductMetadata,
        ),
    ) -> crate::Result<Self> {
        let profile = RequiredEnvVar::try_from((&environment, "VMUX_BUILD_PROFILE"))
            .map(|v| v.0)?
            .to_str()
            .ok_or("Invalid build profile")?;
        let hash = EnvVar::from((&environment, "VMUX_GIT_HASH"))
            .0
            .unwrap_or(OsStr::new(""))
            .to_string_lossy();
        let id = &product["VMUX_HOST_SERVICE_ID"];
        let label = match profile {
            "local" => format!("{id}.{hash}"),
            "release" => id.to_owned(),
            _ => format!("{id}.{profile}"),
        };
        let bundle_id = EnvVar::from((&environment, "VMUX_BUNDLE_ID"))
            .0
            .unwrap_or(OsStr::new("ai.vmux.desktop"))
            .to_string_lossy();
        let name = &product["VMUX_HOST_SERVICE_NAME"];
        let mut info = plist::Dictionary::new();
        for (key, value) in [
            ("CFBundleDevelopmentRegion", "en"),
            ("CFBundleExecutable", name),
            ("CFBundleName", name),
            ("CFBundleDisplayName", name),
            ("CFBundleIdentifier", label.as_str()),
            ("CFBundleInfoDictionaryVersion", "6.0"),
            ("CFBundlePackageType", "APPL"),
            ("CFBundleIconFile", "Vmux"),
        ] {
            info.insert(key.into(), plist::Value::String(value.into()));
        }
        info.insert("LSUIElement".into(), plist::Value::Boolean(true));
        let mut info_bytes = Vec::new();
        plist::Value::Dictionary(info).to_writer_xml(&mut info_bytes)?;
        let mut launch = plist::Value::from_reader(Cursor::new(template))?;
        let dictionary = launch
            .as_dictionary_mut()
            .ok_or("Invalid service launch plist")?;
        dictionary.insert("Label".into(), plist::Value::String(label));
        dictionary.insert(
            "BundleProgram".into(),
            plist::Value::String(format!(
                "Contents/Library/LoginItems/{}/Contents/MacOS/{}",
                &product["VMUX_HOST_SERVICE_BUNDLE"], &product["VMUX_HOST_SERVICE_NAME"]
            )),
        );
        dictionary.insert(
            "AssociatedBundleIdentifiers".into(),
            plist::Value::Array(vec![plist::Value::String(bundle_id.into_owned())]),
        );
        dictionary
            .get_mut("EnvironmentVariables")
            .and_then(plist::Value::as_dictionary_mut)
            .ok_or("Missing launch environment")?
            .insert(
                "VMUX_BUILD_PROFILE".into(),
                plist::Value::String(profile.into()),
            );
        let log = plist::Value::String(format!(
            "/tmp/{}-service.log",
            &product["VMUX_HOST_RUNTIME_STEM"]
        ));
        dictionary.insert("StandardOutPath".into(), log.clone());
        dictionary.insert("StandardErrorPath".into(), log);
        let mut bytes = Vec::new();
        launch.to_writer_xml(&mut bytes)?;
        Ok(Self {
            info: info_bytes,
            launch: bytes,
        })
    }
}

use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::str;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;

use super::queries::{CaptureRequest, IoRequest, PendingFilter};
use super::state::{Failed, Owner, Phase, Purpose, PurposeKind, Received};
use super::{Bundle, CefVersion, DecideStep, Framework, Scope};
use crate::Settings;
use crate::environment::{EnvVar, RequiredEnvVar};
use crate::execution::Failure;
use crate::repository::Checkout;
use crate::storage_runtime::jobs::{
    DirectoryEntries, FileBytes, Inspect, PathMetadata, ReadDirectory, ReadFile, ToolOutput,
};
use crate::{CheckoutSettings, CheckoutSettingsItem};

pub(super) struct ChromiumPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ChromiumPhase {
    Prepare,
    Bundle,
}

impl bevy_app::Plugin for ChromiumPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (ChromiumPhase::Prepare, ChromiumPhase::Bundle)
                .chain()
                .in_set(DecideStep::Chromium),
        )
        .add_systems(
            Update,
            (prepare_cef, validate_cef, inject_web)
                .chain()
                .in_set(ChromiumPhase::Prepare),
        )
        .add_systems(
            Update,
            (bundle_cef, collect_cef, trim_cef)
                .chain()
                .in_set(ChromiumPhase::Bundle),
        );
    }
}

fn prepare_cef(
    mut requests: Query<(Entity, &Scope, &mut Phase), super::queries::ActiveRequest>,
    contexts: Query<CheckoutSettings>,
    bundles: Query<&Bundle>,
    frameworks: Query<&Framework>,
    pending: Query<&Owner, PendingFilter>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase) in &mut requests {
        if !matches!(*phase, Phase::Cef | Phase::Embedded)
            || pending.iter().any(|owner| owner.0 == entity)
        {
            continue;
        };
        let Ok(CheckoutSettingsItem { checkout, settings }) = contexts.get(scope.context) else {
            continue;
        };
        let framework = if *phase == Phase::Embedded {
            let Ok(bundle) = bundles.get(entity) else {
                continue;
            };
            bundle
                .0
                .join("Contents/Frameworks/Chromium Embedded Framework.framework")
        } else if let Ok(framework) = frameworks.get(entity) {
            framework.0.clone()
        } else if let Some(path) = EnvVar::from((&settings.0, "CEF_FRAMEWORK_DIR")).0 {
            PathBuf::from(path)
        } else if let Some(home) = EnvVar::from((&settings.0, "HOME")).0 {
            PathBuf::from(home).join(".local/share/Chromium Embedded Framework.framework")
        } else {
            commands
                .entity(entity)
                .insert(Failed(Failure::from("Missing HOME")));
            continue;
        };
        if *phase == Phase::Cef {
            commands.entity(entity).insert(Framework(framework.clone()));
            commands.spawn(IoRequest::from((
                entity,
                Purpose::from(PurposeKind::CefManifest),
                ReadFile(checkout.root.join("cef/manifest.toml")),
            )));
        }
        let binary = framework.join("Chromium Embedded Framework");
        commands.spawn(IoRequest::from((
            entity,
            Purpose::from(PurposeKind::CefBinary),
            Inspect(binary.clone()),
        )));
        for (purpose, program, argument) in [
            (Purpose::from(PurposeKind::CefArch), "lipo", "-archs"),
            (Purpose::from(PurposeKind::CefVersion), "otool", "-L"),
            (Purpose::from(PurposeKind::CefExport), "nm", "-gU"),
        ] {
            commands.spawn(CaptureRequest::from((
                entity,
                purpose,
                checkout,
                settings,
                program,
                vec![argument.into(), binary.clone().into_os_string()],
            )));
        }
        *phase = if *phase == Phase::Cef {
            Phase::ValidateSource
        } else {
            Phase::ValidateEmbedded
        };
    }
}

fn validate_cef(
    mut requests: Query<
        (
            Entity,
            &Scope,
            &mut Phase,
            Option<&CefVersion>,
            Option<&Bundle>,
        ),
        super::queries::ActiveRequest,
    >,
    manifests: Query<(Entity, &Owner, &Purpose, &FileBytes), With<Received>>,
    metadata: Query<(Entity, &Owner, &Purpose, &PathMetadata), With<Received>>,
    outputs: Query<(Entity, &Owner, &Purpose, &ToolOutput), With<Received>>,
    pending: Query<&Owner, PendingFilter>,
    mut commands: Commands,
) {
    for (entity, _, mut phase, version, bundle) in &mut requests {
        if !matches!(*phase, Phase::ValidateSource | Phase::ValidateEmbedded)
            || pending.iter().any(|owner| owner.0 == entity)
        {
            continue;
        };
        let mut expected = version.map(|version| version.0.clone());
        if *phase == Phase::ValidateSource {
            for (receipt, owner, purpose, bytes) in &manifests {
                if owner.0 != entity
                    || !(purpose.kind == PurposeKind::CefManifest && purpose.entity.is_none())
                {
                    continue;
                };
                if let Ok(version) = CefVersion::try_from(bytes.0.as_slice()) {
                    expected = Some(version.0);
                }
                commands.entity(receipt).despawn();
            }
        }
        let mut executable = false;
        for (receipt, owner, purpose, value) in &metadata {
            if owner.0 != entity
                || !(purpose.kind == PurposeKind::CefBinary && purpose.entity.is_none())
            {
                continue;
            };
            executable = value.0.as_ref().is_some_and(|metadata| {
                metadata.is_file() && crate::platform::ExecutableFile::from(metadata).0
            });
            commands.entity(receipt).despawn();
        }
        let mut arm64 = false;
        let mut version_matches = false;
        let mut exports = false;
        for (receipt, owner, purpose, output) in &outputs {
            if owner.0 != entity {
                continue;
            };
            let Ok(text) = str::from_utf8(&output.0.stdout) else {
                continue;
            };
            match purpose.kind {
                PurposeKind::CefArch => arm64 = text.split_whitespace().any(|arch| arch == "arm64"),
                PurposeKind::CefVersion => {
                    version_matches = expected.as_deref().is_some_and(|expected| {
                        text.split("compatibility version ")
                            .nth(1)
                            .and_then(|value| value.split(',').next())
                            == Some(expected)
                    })
                }
                PurposeKind::CefExport => {
                    exports = text.lines().any(|line| {
                        line.split_whitespace().last() == Some("_cef_set_os_crypt_keys")
                    })
                }
                _ => continue,
            }
            commands.entity(receipt).despawn();
        }
        if !executable || !arm64 || !version_matches || !exports {
            commands.entity(entity).insert(Failed(Failure::from(
                "CEF binary, architecture, version or exports failed validation",
            )));
            continue;
        }
        if let Some(expected) = expected {
            commands.entity(entity).insert(CefVersion(expected));
        }
        if *phase == Phase::ValidateSource {
            *phase = Phase::InjectWeb;
        } else {
            let Some(bundle) = bundle else {
                continue;
            };
            commands.spawn(IoRequest::from((
                entity,
                Purpose::from(PurposeKind::Locales),
                ReadDirectory(
                    bundle.0.join(
                        "Contents/Frameworks/Chromium Embedded Framework.framework/Resources",
                    ),
                ),
            )));
            *phase = Phase::Locales;
        }
    }
}

fn inject_web(
    mut requests: Query<(Entity, &Scope, &mut Phase), super::queries::ActiveRequest>,
    contexts: Query<CheckoutSettings>,
    bundles: Query<&Bundle>,
    pending: Query<&Owner, PendingFilter>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase) in &mut requests {
        if *phase != Phase::InjectWeb || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let (Ok(CheckoutSettingsItem { checkout, settings }), Ok(bundle)) =
            (contexts.get(scope.context), bundles.get(entity))
        else {
            continue;
        };
        let web = bundle.0.join("Contents/Resources/webview-apps");
        commands.spawn(CaptureRequest::from((
            entity,
            Purpose::from(PurposeKind::Copy),
            checkout,
            settings,
            "rm",
            vec!["-rf".into(), web.clone().into_os_string()],
        )));
        *phase = Phase::BundleCef;
    }
}

fn bundle_cef(
    mut requests: Query<(Entity, &Scope, &mut Phase), super::queries::ActiveRequest>,
    contexts: Query<CheckoutSettings>,
    bundles: Query<&Bundle>,
    frameworks: Query<&Framework>,
    pending: Query<&Owner, PendingFilter>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase) in &mut requests {
        if !matches!(
            *phase,
            Phase::BundleCef | Phase::WebCopy | Phase::InspectEmbedded
        ) || pending.iter().any(|owner| owner.0 == entity)
        {
            continue;
        };
        let (Ok(CheckoutSettingsItem { checkout, settings }), Ok(bundle), Ok(_framework)) = (
            contexts.get(scope.context),
            bundles.get(entity),
            frameworks.get(entity),
        ) else {
            continue;
        };
        if *phase == Phase::BundleCef {
            let web = bundle.0.join("Contents/Resources/webview-apps/_shared");
            commands.spawn(CaptureRequest::from((
                entity,
                Purpose::from(PurposeKind::Copy),
                checkout,
                settings,
                "mkdir",
                vec!["-p".into(), web.clone().into_os_string()],
            )));
            *phase = Phase::WebCopy;
            continue;
        }
        if *phase == Phase::WebCopy {
            let web_dir = crate::project_config::DxProjectConfig::try_from(&checkout.root)
                .ok()
                .and_then(|config| config.packaging.and_then(|pkg| pkg.web_bundle_dir))
                .unwrap_or_else(|| "dist".into());
            commands.spawn(CaptureRequest::from((
                entity,
                Purpose::from(PurposeKind::Copy),
                checkout,
                settings,
                "cp",
                vec![
                    "-R".into(),
                    checkout.root.join(web_dir).join(".").into_os_string(),
                    bundle
                        .0
                        .join("Contents/Resources/webview-apps/_shared")
                        .into_os_string(),
                ],
            )));
            commands.spawn(IoRequest::from((
                entity,
                Purpose::from(PurposeKind::Embedded),
                Inspect(
                    bundle
                        .0
                        .join("Contents/Frameworks/Chromium Embedded Framework.framework"),
                ),
            )));
            *phase = Phase::InspectEmbedded;
            continue;
        }
    }
}

fn collect_cef(
    mut requests: Query<(Entity, &Scope, &mut Phase), super::queries::ActiveRequest>,
    contexts: Query<CheckoutSettings>,
    bundles: Query<&Bundle>,
    frameworks: Query<&Framework>,
    metadata: Query<(Entity, &Owner, &Purpose, &PathMetadata), With<Received>>,
    pending: Query<&Owner, PendingFilter>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase) in &mut requests {
        if !matches!(
            *phase,
            Phase::BundleCef | Phase::WebCopy | Phase::InspectEmbedded
        ) || pending.iter().any(|owner| owner.0 == entity)
        {
            continue;
        };
        let (Ok(CheckoutSettingsItem { checkout, settings }), Ok(bundle), Ok(framework)) = (
            contexts.get(scope.context),
            bundles.get(entity),
            frameworks.get(entity),
        ) else {
            continue;
        };
        let mut inspected = false;
        let mut embedded = false;
        for (receipt, owner, purpose, value) in &metadata {
            if owner.0 == entity
                && (purpose.kind == PurposeKind::Embedded && purpose.entity.is_none())
            {
                inspected = true;
                embedded = value.0.as_ref().is_some_and(|value| value.is_dir());
                commands.entity(receipt).despawn();
            }
        }
        if !inspected {
            continue;
        };
        let verifier = match RequiredEnvVar::try_from((&settings.0, "VMUX_DX_BIN")).map(|v| v.0) {
            Ok(binary) => binary.to_owned(),
            Err(error) => {
                commands.entity(entity).insert(Failed(Failure::from(error)));
                continue;
            }
        };
        commands.spawn(CaptureRequest::from((
            entity,
            Purpose::from(PurposeKind::Copy),
            checkout,
            settings,
            verifier,
            vec![
                "internal".into(),
                "verify-web-bundle".into(),
                "--".into(),
                bundle
                    .0
                    .join("Contents/Resources/webview-apps/_shared")
                    .into_os_string(),
            ],
        )));
        if !embedded {
            match FrameworkBundleCall::try_from((framework, checkout, settings, bundle)) {
                Ok(FrameworkBundleCall(tool, args)) => {
                    commands.spawn(CaptureRequest::from((
                        entity,
                        Purpose::from(PurposeKind::Copy),
                        checkout,
                        settings,
                        tool,
                        args,
                    )));
                }
                Err(error) => {
                    commands.entity(entity).insert(Failed(Failure::from(error)));
                    continue;
                }
            }
        }
        *phase = Phase::Embedded;
    }
}

struct FrameworkBundleCall(OsString, Vec<OsString>);

impl TryFrom<(&Framework, &Checkout, &Settings, &Bundle)> for FrameworkBundleCall {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (framework, checkout, settings, bundle): (&Framework, &Checkout, &Settings, &Bundle),
    ) -> crate::Result<Self> {
        let project = crate::project_config::DxProjectConfig::try_from(&checkout.root)?;
        let cef = project
            .packaging
            .as_ref()
            .and_then(|pkg| pkg.cef.as_ref())
            .ok_or("Missing [packaging.cef] in vmux.toml")?;
        let tool = EnvVar::from((&settings.0, cef.bundle_tool_env.as_str()))
            .0
            .unwrap_or(OsStr::new(&cef.bundle_tool))
            .to_owned();
        let bundle_id = EnvVar::from((&settings.0, "VMUX_BUNDLE_ID"))
            .0
            .unwrap_or(OsStr::new("ai.vmux.desktop"))
            .to_owned();
        let args = vec![
            "--app".into(),
            bundle.0.clone().into_os_string(),
            "--bundle-id-base".into(),
            bundle_id,
            "--bin-name".into(),
            <(&str, &str)>::from(&project).1.into(),
            "--cef-framework".into(),
            framework.0.clone().into_os_string(),
            "--helper-bin".into(),
            crate::repository::CheckoutDirectory::from((checkout, "release"))
                .0
                .join(&cef.helper_bin)
                .into_os_string(),
            "--no-sign".into(),
        ];
        Ok(Self(tool, args))
    }
}

fn trim_cef(
    mut requests: Query<(Entity, &Scope, &mut Phase), super::queries::ActiveRequest>,
    contexts: Query<CheckoutSettings>,
    bundles: Query<&Bundle>,
    entries: Query<(Entity, &Owner, &Purpose, &DirectoryEntries), With<Received>>,
    pending: Query<&Owner, PendingFilter>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase) in &mut requests {
        if *phase != Phase::Locales || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let (Ok(CheckoutSettingsItem { checkout, settings }), Ok(_)) =
            (contexts.get(scope.context), bundles.get(entity))
        else {
            continue;
        };
        for (receipt, owner, purpose, value) in &entries {
            if owner.0 != entity
                || !(purpose.kind == PurposeKind::Locales && purpose.entity.is_none())
            {
                continue;
            };
            let mut english = false;
            for (path, metadata) in &value.0 {
                let name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("");
                english |= name == "en.lproj" && metadata.is_dir();
                if name.ends_with(".lproj")
                    && !matches!(name, "en.lproj" | "en_GB.lproj" | "Base.lproj")
                {
                    commands.spawn(CaptureRequest::from((
                        entity,
                        Purpose::from(PurposeKind::Copy),
                        checkout,
                        settings,
                        "rm",
                        vec!["-rf".into(), path.clone().into_os_string()],
                    )));
                }
            }
            if !english {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from("CEF English locale is missing")));
            }
            commands.entity(receipt).despawn();
        }
        *phase = Phase::Resources;
    }
}

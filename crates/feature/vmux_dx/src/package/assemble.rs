use super::Bundle;
use super::DecideStep;
use super::Desktop;
use super::Fast;
use super::Keys;
use super::Title;
use super::queries::Inputs;
use super::queries::Pending;
use super::queries::Replies;
use super::queries::Requests;
use super::queries::Writer;
use super::state::Arguments;
use super::state::Phase;
use super::state::Purpose;
use super::state::PurposeKind;
use crate::Settings;
use crate::driver::package::Hash;
use crate::driver::storage::FileBytes;
use crate::driver::storage::Inspect;
use crate::driver::storage::ReadFile;
use crate::execution::Failure;
use crate::repository::Checkout;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::ffi::OsStr;
use std::ffi::OsString;

pub(super) struct AssemblePlugin;

impl bevy_app::Plugin for AssemblePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                (execute_packager, run_packager).chain(),
                title_desktop,
                postprocess_desktop,
                inspect_desktop,
            )
                .chain()
                .in_set(DecideStep::Assemble),
        );
    }
}

fn execute_packager(
    mut requests: Requests,
    inputs: Inputs,
    prepared: Query<(), With<Arguments>>,
    keys: Keys,
    mut contexts: Query<(&Checkout, &mut Settings)>,
    mut io: Writer,
) {
    let Inputs {
        desktops,
        fast,
        manifests,
        versions,
        names,
        staging,
        bundles,
        ..
    } = inputs;
    for (entity, scope, phase) in &mut requests {
        if *phase != Phase::Packager || prepared.contains(entity) {
            continue;
        };
        let (
            Ok(desktop),
            Ok(manifest),
            Ok(version),
            Ok(name),
            Ok(staging),
            Ok(bundle),
            Ok((checkout, mut settings)),
        ) = (
            desktops.get(entity),
            manifests.get(entity),
            versions.get(entity),
            names.get(entity),
            staging.get(entity),
            bundles.get(entity),
            contexts.get_mut(scope.context),
        )
        else {
            continue;
        };
        let result = (|| -> crate::Result<Vec<OsString>> {
            let product = settings.0.product(&checkout.root)?;
            let mut config = manifest.configuration(&product)?;
            config["name"] = "vmux_desktop".into();
            config["product-name"] = name.as_str().into();
            config["identifier"] = settings
                .0
                .required("VMUX_BUNDLE_ID")?
                .to_string_lossy()
                .into_owned()
                .into();
            config["version"] = version.0.clone().into();
            config["out-dir"] = staging.0.path().to_string_lossy().into_owned().into();
            config["binaries-dir"] = checkout
                .directory("release")
                .to_string_lossy()
                .into_owned()
                .into();
            settings.0.set("VMUX_APP_BUNDLE", bundle.0.as_os_str());
            settings.0.set("APP_BUNDLE", bundle.0.as_os_str());
            if let Some(keychain) = keys.keychain(entity) {
                settings.0.set("CODESIGN_KEYCHAIN", keychain.0.as_os_str());
            }
            let mut arguments = vec![
                "packager".into(),
                "--config".into(),
                serde_json::to_string(&config)?.into(),
            ];
            if let Some(target) = settings.0.get("CARGO_BUILD_TARGET") {
                arguments.extend(["--target".into(), target.to_owned()]);
            }
            if desktop.profile == "local" || fast.get(entity).is_ok_and(|fast| fast.0) {
                arguments.extend(["--formats".into(), "app".into()]);
            }
            Ok(arguments)
        })();
        match result {
            Ok(arguments) => {
                io.commands.entity(entity).insert(Arguments(arguments));
            }
            Err(error) => {
                io.fail(entity, Failure::from_error(error));
            }
        }
    }
}

fn run_packager(
    mut requests: Requests,
    prepared: Query<&Arguments>,
    contexts: Query<(&Checkout, &Settings)>,
    mut io: Writer,
) {
    for (entity, scope, mut phase) in &mut requests {
        if *phase != Phase::Packager {
            continue;
        }
        let Ok(arguments) = prepared.get(entity) else {
            continue;
        };
        let Ok((checkout, settings)) = contexts.get(scope.context) else {
            continue;
        };
        io.capture(
            entity,
            Purpose::new(PurposeKind::Packager),
            checkout,
            settings,
            settings
                .0
                .get("CARGO_BIN")
                .unwrap_or(OsStr::new("cargo"))
                .to_owned(),
            arguments.0.clone(),
        );
        *phase = Phase::Packaged;
    }
}

fn title_desktop(
    mut requests: Requests,
    bundles: Query<&Bundle>,
    titles: Query<&Title>,
    files: Replies<FileBytes>,
    pending: Pending,
    mut io: Writer,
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
            io.request(
                entity,
                Purpose::new(PurposeKind::AppPlist),
                ReadFile(bundle.0.join("Contents/Info.plist")),
            );
            *phase = Phase::Title;
            continue;
        }
        let Ok(title) = titles.get(entity) else {
            continue;
        };
        for (receipt, owner, purpose, bytes) in &files {
            if owner.0 != entity || !purpose.is(PurposeKind::AppPlist) {
                continue;
            };
            let result = (|| -> crate::Result<Vec<u8>> {
                let mut value = plist::Value::from_reader(std::io::Cursor::new(&bytes.0))?;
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
                    io.write(entity, bundle.0.join("Contents/Info.plist"), bytes);
                    *phase = Phase::Postprocess;
                }
                Err(error) => {
                    io.fail(entity, Failure::from_error(error));
                }
            }
            io.commands.entity(receipt).despawn();
        }
    }
}

fn postprocess_desktop(
    mut requests: Requests,
    desktops: Query<&Desktop>,
    fast: Query<&Fast>,
    contexts: Query<(&Checkout, &Settings)>,
    pending: Pending,
    mut io: Writer,
) {
    for (entity, scope, mut phase) in &mut requests {
        if *phase != Phase::Postprocess || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let (Ok(desktop), Ok((checkout, settings))) =
            (desktops.get(entity), contexts.get(scope.context))
        else {
            continue;
        };
        if desktop.profile == "local" || fast.get(entity).is_ok_and(|fast| fast.0) {
            let program = match settings.0.required("VMUX_DX_BIN") {
                Ok(program) => program.to_owned(),
                Err(error) => {
                    io.fail(entity, Failure::from_error(error));
                    continue;
                }
            };
            io.capture(
                entity,
                Purpose::new(PurposeKind::Postprocess),
                checkout,
                settings,
                program,
                vec!["internal".into(), "finalize-package".into()],
            );
        }
        *phase = Phase::InspectBundle;
    }
}

fn inspect_desktop(
    mut requests: Requests,
    contexts: Query<(&Checkout, &Settings)>,
    bundles: Query<&Bundle>,
    pending: Pending,
    mut io: Writer,
) {
    for (entity, scope, mut phase) in &mut requests {
        if *phase != Phase::InspectBundle || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let (Ok((checkout, settings)), Ok(bundle)) =
            (contexts.get(scope.context), bundles.get(entity))
        else {
            continue;
        };
        let product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.fail(entity, Failure::from_error(error));
                continue;
            }
        };
        let mut required = vec!["Contents/MacOS/vmux_vm".into(), "Contents/MacOS/vmux_desktop".into(), "Contents/MacOS/vmux".into(), "Contents/Frameworks/vmux_desktop Helper.app/Contents/MacOS/vmux_desktop Helper".into(), "Contents/Frameworks/vmux_desktop Helper.app/Contents/Resources/Vmux.icns".into(), "Contents/Frameworks/vmux_desktop Helper (Renderer).app/Contents/MacOS/vmux_desktop Helper (Renderer)".into(), "Contents/Info.plist".into(), "Contents/Resources/Vmux.icns".into(), "Contents/Resources/crash_reporter.cfg".into()];
        required.extend([
            format!(
                "Contents/Library/LoginItems/{}/Contents/MacOS/{}",
                product.value("VMUX_HOST_SERVICE_BUNDLE"),
                product.value("VMUX_HOST_SERVICE_NAME")
            ),
            format!(
                "Contents/Library/LoginItems/{}/Contents/Resources/Vmux.icns",
                product.value("VMUX_HOST_SERVICE_BUNDLE")
            ),
            format!(
                "Contents/Library/LaunchAgents/{}",
                product.value("VMUX_HOST_AGENT_PLIST")
            ),
        ]);
        for path in required {
            io.request(
                entity,
                Purpose::new(PurposeKind::BundleRequired),
                Inspect(bundle.0.join(path)),
            );
        }
        for path in [
            "Contents/MacOS/vmux_service",
            "Contents/Frameworks/Vmux Helper.app",
        ] {
            io.request(
                entity,
                Purpose::new(PurposeKind::BundleForbidden),
                Inspect(bundle.0.join(path)),
            );
        }
        io.request(
            entity,
            Purpose::new(PurposeKind::BundleLaunch),
            ReadFile(
                bundle
                    .0
                    .join("Contents/Library/LaunchAgents")
                    .join(product.value("VMUX_HOST_AGENT_PLIST")),
            ),
        );
        io.request(
            entity,
            Purpose::new(PurposeKind::CliHash),
            Hash(bundle.0.join("Contents/MacOS/vmux")),
        );
        io.request(
            entity,
            Purpose::new(PurposeKind::DesktopHash),
            Hash(bundle.0.join("Contents/MacOS/vmux_desktop")),
        );
        *phase = Phase::VerifyBundle;
    }
}

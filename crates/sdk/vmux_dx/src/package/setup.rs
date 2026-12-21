use super::CleanupPhase;
use super::DecideStep;
use super::Desktop;
use super::Fast;
use super::Identifier;
use super::Manifest;
use super::Title;
use super::Version;
use super::queries::Receipts;
use super::queries::Requests;
use super::queries::Writer;
use super::state::CargoPhase;
use super::state::Optional;
use super::state::Phase;
use super::state::Purpose;
use super::state::PurposeKind;
use crate::Settings;
use crate::driver::storage::ReadFile;
use crate::driver::tooling::CreateDirectory;
use crate::execution::Failure;
use crate::repository::Checkout;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::ffi::OsStr;

pub(super) struct SetupPlugin;

impl bevy_app::Plugin for SetupPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (prepare_desktop, configure_desktop)
                .chain()
                .in_set(DecideStep::Setup),
        );
    }
}

fn prepare_desktop(
    mut requests: Requests,
    cargo: Query<&CargoPhase>,
    desktops: Query<&Desktop>,
    contexts: Query<(&Checkout, &Settings)>,
    mut io: Writer,
) {
    for (entity, scope, mut phase) in &mut requests {
        if *phase != Phase::Start {
            continue;
        };
        let Ok(desktop) = desktops.get(entity) else {
            continue;
        };
        if !cargo
            .get(entity)
            .is_ok_and(|phase| *phase == CargoPhase::Ready)
        {
            continue;
        };
        let Ok((checkout, settings)) = contexts.get(scope.context) else {
            continue;
        };
        if !cfg!(target_os = "macos") {
            io.fail(entity, Failure::message("Desktop packaging requires macOS"));
            continue;
        };
        let fast = settings.0.get("VMUX_CI_FAST_PACKAGE") == Some(OsStr::new("1"));
        if fast {
            let event = settings.0.get("GITHUB_EVENT_NAME");
            let feature = event == Some(OsStr::new("push"))
                && settings.0.get("VMUX_CI_PREFLIGHT") == Some(OsStr::new("true"))
                && settings
                    .0
                    .get("GITHUB_REF")
                    .and_then(OsStr::to_str)
                    .and_then(|reference| reference.strip_prefix("refs/heads/"))
                    .is_some_and(|branch| {
                        !branch.is_empty()
                            && !matches!(branch, "main" | "master")
                            && !branch.starts_with("release/")
                    });
            if desktop.profile != "release"
                || settings.0.get("IS_RELEASE_PR") == Some(OsStr::new("1"))
                || !(event == Some(OsStr::new("pull_request")) || feature)
            {
                io.fail(entity, Failure::message("Fast package mode requires a non-release pull request or verified feature preflight"));
                continue;
            };
        }
        io.commands.entity(entity).insert(Fast(fast));
        io.request(
            entity,
            Purpose::new(PurposeKind::Metadata),
            ReadFile(checkout.root.join("Cargo.toml")),
        );
        let app_manifest = crate::project_config::DxProjectConfig::load(&checkout.root)
            .ok()
            .and_then(|config| config.targets.desktop.and_then(|d| d.manifest_path))
            .unwrap_or_else(|| "Cargo.toml".into());
        io.request(
            entity,
            Purpose::new(PurposeKind::AppManifest),
            ReadFile(checkout.root.join(app_manifest)),
        );
        io.capture(
            entity,
            Purpose::new(PurposeKind::Revision),
            checkout,
            settings,
            "git",
            vec!["rev-parse".into(), "--short=7".into(), "HEAD".into()],
        );
        let branch = io.capture(
            entity,
            Purpose::new(PurposeKind::Branch),
            checkout,
            settings,
            "git",
            vec![
                "symbolic-ref".into(),
                "--quiet".into(),
                "--short".into(),
                "HEAD".into(),
            ],
        );
        io.commands.entity(branch).insert(Optional);
        *phase = Phase::Metadata;
    }
}

fn configure_desktop(
    mut requests: Requests,
    receipts: Receipts,
    desktops: Query<&Desktop>,
    fast: Query<&Fast>,
    mut contexts: Query<(&Checkout, &mut Settings)>,
    mut io: Writer,
) {
    let Receipts {
        files,
        outputs,
        pending,
        ..
    } = receipts;
    for (entity, scope, mut phase) in &mut requests {
        if *phase != Phase::Metadata || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let Ok(desktop) = desktops.get(entity) else {
            continue;
        };
        let Ok((checkout, mut settings)) = contexts.get_mut(scope.context) else {
            continue;
        };
        let result = (|| -> crate::Result<()> {
            let mut revision = None;
            let mut branch = None;
            for (receipt, owner, purpose, output) in &outputs {
                if owner.0 != entity {
                    continue;
                };
                match purpose.kind {
                    PurposeKind::Revision => {
                        revision = Some(std::str::from_utf8(&output.0.stdout)?.trim().to_owned())
                    }
                    PurposeKind::Branch if output.0.status.success() => {
                        branch = Some(std::str::from_utf8(&output.0.stdout)?.trim().to_owned())
                    }
                    PurposeKind::Branch => {}
                    _ => continue,
                }
                io.commands.entity(receipt).despawn();
            }
            let revision = revision.ok_or("Missing Git revision")?;
            if revision.len() != 7 || !revision.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Err("Invalid Git revision".into());
            };
            for (receipt, owner, purpose, bytes) in &files {
                if owner.0 != entity {
                    continue;
                };
                let table: toml::Table = std::str::from_utf8(&bytes.0)?.parse()?;
                match purpose.kind {
                    PurposeKind::Metadata => {
                        io.commands.entity(entity).insert(Version(
                            table
                                .get("workspace")
                                .and_then(|value| value.get("package"))
                                .and_then(|value| value.get("version"))
                                .and_then(toml::Value::as_str)
                                .ok_or("Missing workspace version")?
                                .into(),
                        ));
                    }
                    PurposeKind::AppManifest => {
                        io.commands.entity(entity).insert(Manifest(table));
                    }
                    _ => continue,
                }
                io.commands.entity(receipt).despawn();
            }
            let product = settings.0.product(&checkout.root)?;
            for (&key, value) in product.values() {
                settings.0.set(key, value.as_str());
            }
            if (desktop.profile == "local" || fast.get(entity).is_ok_and(|fast| fast.0))
                && !settings.0.present("SKIP_NOTARIZE")
            {
                settings.0.set("SKIP_NOTARIZE", "1");
            }
            let labels = ConfiguredDesktopLabels::from((
                checkout,
                &product,
                desktop,
                revision.as_str(),
                branch,
                &*settings,
            ));
            for (key, value) in labels.env {
                settings.0.set(key, value);
            }
            io.commands
                .entity(entity)
                .insert((labels.name, labels.identifier, labels.title));
            settings
                .0
                .set("VMUX_DX_BIN", std::env::current_exe()?.as_os_str());
            io.commands.entity(entity).insert(CleanupPhase::Start);
            io.request(
                entity,
                Purpose::new(PurposeKind::Staging),
                CreateDirectory(crate::repository::CheckoutOps(checkout).directory("release")),
            );
            Ok(())
        })();
        if let Err(error) = result {
            io.fail(entity, Failure::from_error(error));
            continue;
        };
        *phase = Phase::Staging;
    }
}

struct ConfiguredDesktopLabels {
    name: Name,
    identifier: Identifier,
    title: Title,
    env: Vec<(&'static str, std::ffi::OsString)>,
}

impl
    From<(
        &Checkout,
        &crate::product::ProductMetadata,
        &Desktop,
        &str,
        Option<String>,
        &Settings,
    )> for ConfiguredDesktopLabels
{
    fn from(
        (checkout, product, desktop, revision, branch, settings): (
            &Checkout,
            &crate::product::ProductMetadata,
            &Desktop,
            &str,
            Option<String>,
            &Settings,
        ),
    ) -> Self {
        let name = if desktop.profile == "local" {
            format!("{} ({revision})", product.value("VMUX_HOST_NAME"))
        } else {
            product.value("VMUX_HOST_NAME").to_owned()
        };
        let identifier = if desktop.profile == "local" {
            format!("{}.{revision}", product.value("VMUX_HOST_BUNDLE_ID"))
        } else {
            product.value("VMUX_HOST_BUNDLE_ID").to_owned()
        };
        let title = if desktop.profile == "local" {
            format!(
                "{} ({})",
                product.value("VMUX_HOST_NAME"),
                branch
                    .filter(|branch| !branch.is_empty())
                    .unwrap_or_else(|| revision.to_owned())
            )
        } else {
            product.value("VMUX_HOST_NAME").to_owned()
        };
        let mut env = vec![
            ("VMUX_GIT_HASH", revision.into()),
            ("VMUX_BUNDLE_ID", identifier.as_str().into()),
            ("VMUX_BUILD_PROFILE", desktop.profile.as_str().into()),
            (
                "VMUX_CARGO_RELEASE_DIR",
                crate::repository::CheckoutOps(checkout)
                    .directory("release")
                    .into_os_string(),
            ),
            (
                "VMUX_TARGET_LOCK_TARGET",
                checkout.target.as_os_str().into(),
            ),
            (
                "VMUX_TARGET_LOCK_OWNER_PID",
                std::process::id().to_string().into(),
            ),
            (
                "VMUX_BUILD_STORAGE_TARGET",
                checkout.target.as_os_str().into(),
            ),
            ("VMUX_BUILD_STORAGE_ROOT", checkout.root.as_os_str().into()),
        ];
        if let Some(binary) = settings
            .0
            .get("TAILWINDCSS_BIN")
            .filter(|value| !value.is_empty())
            .map(OsStr::to_owned)
        {
            env.push(("TAILWINDCSS", binary));
        } else if let Some(binary) = settings
            .0
            .get("TAILWINDCSS")
            .filter(|value| !value.is_empty())
            .map(OsStr::to_owned)
        {
            env.push(("TAILWINDCSS_BIN", binary));
        }
        Self {
            name: Name::new(name),
            identifier: Identifier(Some(identifier)),
            title: Title(title),
            env,
        }
    }
}

use super::CleanupPhase;
use super::DecideStep;
use super::Desktop;
use super::Fast;
use super::Identifier;
use super::Manifest;
use super::Scope;
use super::Title;
use super::Version;
use super::queries::{ActiveRequest, CaptureRequest, IoRequest, PendingFilter};
use super::state::CargoPhase;
use super::state::Optional;
use super::state::Owner;
use super::state::Phase;
use super::state::Purpose;
use super::state::PurposeKind;
use super::state::Received;
use crate::Settings;
use crate::environment::{EnvPresent, EnvVar};
use crate::execution::Failure;
use crate::platform::Host;
use crate::product::ProductMetadata;
use crate::repository::Checkout;
use crate::storage_runtime::jobs::{FileBytes, ReadFile, ToolOutput};
use crate::tooling::jobs::CreateDirectory;
use crate::{CheckoutSettings, CheckoutSettingsItem};
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::env;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::process;
use std::str;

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
    mut requests: Query<(Entity, &Scope, &mut Phase), ActiveRequest>,
    cargo: Query<&CargoPhase>,
    desktops: Query<&Desktop>,
    contexts: Query<CheckoutSettings>,
    mut commands: Commands,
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
        let Ok(CheckoutSettingsItem { checkout, settings }) = contexts.get(scope.context) else {
            continue;
        };
        if !Host::IS_MACOS {
            commands
                .entity(entity)
                .insert(super::state::Failed(Failure::from(
                    "Desktop packaging requires macOS",
                )));
            continue;
        };
        let fast = EnvVar::from((&settings.0, "VMUX_CI_FAST_PACKAGE")).0 == Some(OsStr::new("1"));
        if fast {
            let event = EnvVar::from((&settings.0, "GITHUB_EVENT_NAME")).0;
            let feature = event == Some(OsStr::new("push"))
                && EnvVar::from((&settings.0, "VMUX_CI_PREFLIGHT")).0 == Some(OsStr::new("true"))
                && EnvVar::from((&settings.0, "GITHUB_REF"))
                    .0
                    .and_then(OsStr::to_str)
                    .and_then(|reference| reference.strip_prefix("refs/heads/"))
                    .is_some_and(|branch| {
                        !branch.is_empty()
                            && !matches!(branch, "main" | "master")
                            && !branch.starts_with("release/")
                    });
            if desktop.profile != "release"
                || EnvVar::from((&settings.0, "IS_RELEASE_PR")).0 == Some(OsStr::new("1"))
                || !(event == Some(OsStr::new("pull_request")) || feature)
            {
                commands.entity(entity).insert(super::state::Failed(Failure::from("Fast package mode requires a non-release pull request or verified feature preflight")));
                continue;
            };
        }
        commands.entity(entity).insert(Fast(fast));
        commands.spawn(IoRequest::from((
            entity,
            Purpose::from(PurposeKind::Metadata),
            ReadFile(checkout.root.join("Cargo.toml")),
        )));
        let app_manifest = crate::project_config::DxProjectConfig::try_from(&checkout.root)
            .ok()
            .and_then(|config| config.targets.desktop.and_then(|d| d.manifest_path))
            .unwrap_or_else(|| "Cargo.toml".into());
        commands.spawn(IoRequest::from((
            entity,
            Purpose::from(PurposeKind::AppManifest),
            ReadFile(checkout.root.join(app_manifest)),
        )));
        commands.spawn(CaptureRequest::from((
            entity,
            Purpose::from(PurposeKind::Revision),
            checkout,
            settings,
            "git",
            vec!["rev-parse".into(), "--short=7".into(), "HEAD".into()],
        )));
        let branch = commands
            .spawn(CaptureRequest::from((
                entity,
                Purpose::from(PurposeKind::Branch),
                checkout,
                settings,
                "git",
                vec![
                    "symbolic-ref".into(),
                    "--quiet".into(),
                    "--short".into(),
                    "HEAD".into(),
                ],
            )))
            .id();
        commands.entity(branch).insert(Optional);
        *phase = Phase::Metadata;
    }
}

fn configure_desktop(
    mut requests: Query<(Entity, &Scope, &mut Phase, &Desktop, Option<&Fast>), ActiveRequest>,
    outputs: Query<(Entity, &Owner, &Purpose, &ToolOutput), With<Received>>,
    files: Query<(Entity, &Owner, &Purpose, &FileBytes), With<Received>>,
    pending: Query<&Owner, PendingFilter>,
    mut contexts: Query<(&Checkout, &mut Settings)>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase, desktop, fast) in &mut requests {
        if *phase != Phase::Metadata || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let Ok((checkout, mut settings)) = contexts.get_mut(scope.context) else {
            continue;
        };
        let result = (|| -> crate::Result<()> {
            let (mut revision, mut branch) = (None, None);
            for (receipt, owner, purpose, output) in &outputs {
                if owner.0 != entity {
                    continue;
                };
                match purpose.kind {
                    PurposeKind::Revision => {
                        revision = Some(str::from_utf8(&output.0.stdout)?.trim().to_owned());
                    }
                    PurposeKind::Branch if output.0.status.success() => {
                        branch = Some(str::from_utf8(&output.0.stdout)?.trim().to_owned());
                    }
                    PurposeKind::Branch => {}
                    _ => continue,
                }
                commands.entity(receipt).despawn();
            }
            let revision = revision.ok_or("Missing Git revision")?;
            if revision.len() != 7 || !revision.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Err("Invalid Git revision".into());
            };
            for (receipt, owner, purpose, bytes) in &files {
                if owner.0 != entity {
                    continue;
                };
                let table: toml::Table = str::from_utf8(&bytes.0)?.parse()?;
                match purpose.kind {
                    PurposeKind::Metadata => {
                        let version = table
                            .get("workspace")
                            .and_then(|v| v.get("package")?.get("version")?.as_str())
                            .ok_or("Missing workspace version")?;
                        commands.entity(entity).insert(Version(version.into()));
                    }
                    PurposeKind::AppManifest => {
                        commands.entity(entity).insert(Manifest(table));
                    }
                    _ => continue,
                }
                commands.entity(receipt).despawn();
            }
            let is_fast = fast.is_some_and(|fast| fast.0);
            let labels = ConfiguredDesktopLabels::try_from((
                checkout,
                desktop,
                is_fast,
                revision.as_str(),
                branch,
                &*settings,
            ))?;
            for (key, value) in labels.env {
                settings.0.values.insert((key).into(), value);
            }
            commands.entity(entity).insert((
                labels.name,
                labels.identifier,
                labels.title,
                CleanupPhase::Start,
            ));
            let staging = Purpose::from(PurposeKind::Staging);
            commands.spawn(IoRequest::from((
                entity,
                staging,
                CreateDirectory(labels.release_dir),
            )));
            Ok(())
        })();
        if let Err(error) = result {
            commands
                .entity(entity)
                .insert(super::state::Failed(Failure::from(error)));
            continue;
        };
        *phase = Phase::Staging;
    }
}

struct ConfiguredDesktopLabels {
    name: Name,
    identifier: Identifier,
    title: Title,
    release_dir: PathBuf,
    env: Vec<(&'static str, OsString)>,
}

impl TryFrom<(&Checkout, &Desktop, bool, &str, Option<String>, &Settings)>
    for ConfiguredDesktopLabels
{
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (checkout, desktop, is_fast, revision, branch, settings): (
            &Checkout,
            &Desktop,
            bool,
            &str,
            Option<String>,
            &Settings,
        ),
    ) -> crate::Result<Self> {
        let product = ProductMetadata::try_from((&settings.0, &checkout.root))?;
        let host = &product["VMUX_HOST_NAME"];
        let bundle_id = &product["VMUX_HOST_BUNDLE_ID"];
        let (name, identifier, title) = if desktop.profile == "local" {
            let label = branch
                .filter(|b| !b.is_empty())
                .unwrap_or_else(|| revision.to_owned());
            (
                format!("{host} ({revision})"),
                format!("{bundle_id}.{revision}"),
                format!("{host} ({label})"),
            )
        } else {
            (host.to_owned(), bundle_id.to_owned(), host.to_owned())
        };
        let release_dir = crate::repository::CheckoutDirectory::from((checkout, "release")).0;
        let mut env: Vec<(&'static str, OsString)> = product
            .values
            .iter()
            .map(|(&key, value)| (key, value.as_str().into()))
            .collect();
        if (desktop.profile == "local" || is_fast)
            && !EnvPresent::from((&settings.0, "SKIP_NOTARIZE")).0
        {
            env.push(("SKIP_NOTARIZE", "1".into()));
        }
        let pid = process::id().to_string();
        env.extend([
            ("VMUX_GIT_HASH", revision.into()),
            ("VMUX_BUNDLE_ID", identifier.as_str().into()),
            ("VMUX_BUILD_PROFILE", desktop.profile.as_str().into()),
            ("VMUX_CARGO_RELEASE_DIR", release_dir.as_os_str().into()),
            (
                "VMUX_TARGET_LOCK_TARGET",
                checkout.target.as_os_str().into(),
            ),
            ("VMUX_TARGET_LOCK_OWNER_PID", pid.into()),
            (
                "VMUX_BUILD_STORAGE_TARGET",
                checkout.target.as_os_str().into(),
            ),
            ("VMUX_BUILD_STORAGE_ROOT", checkout.root.as_os_str().into()),
            ("VMUX_DX_BIN", env::current_exe()?.into_os_string()),
        ]);
        if let Some(binary) = EnvVar::from((&settings.0, "TAILWINDCSS_BIN"))
            .0
            .filter(|value| !value.is_empty())
            .map(OsStr::to_owned)
        {
            env.push(("TAILWINDCSS", binary));
        } else if let Some(binary) = EnvVar::from((&settings.0, "TAILWINDCSS"))
            .0
            .filter(|value| !value.is_empty())
            .map(OsStr::to_owned)
        {
            env.push(("TAILWINDCSS_BIN", binary));
        }
        Ok(Self {
            name: Name::new(name),
            identifier: Identifier(Some(identifier)),
            title: Title(title),
            release_dir,
            env,
        })
    }
}

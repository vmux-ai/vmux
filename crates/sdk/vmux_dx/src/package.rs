use std::ffi::OsString;
use std::path::PathBuf;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_job::JobSet;

use crate::cli_package::jobs::CreateTemporary;
use crate::storage_runtime::jobs::{Capture, Inspect, ReadDirectory, ReadFile};
use crate::tooling::jobs::CreateDirectory;
use jobs::{CleanupCapture, Copy, Hash, Write};
use state::Phase;

mod assemble;
mod build_binaries;
mod chromium;
mod codesign;
mod deliver;
mod frontend;
mod helper_app;
mod io;
pub(crate) mod jobs;
mod keyring;
mod leases;
mod lifecycle;
mod notary;
mod provisioning;
mod queries;
mod setup;
mod state;

pub(crate) struct PackagePlugin;

impl bevy_app::Plugin for PackagePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            (
                io::IoPlugin::<Capture>::default(),
                io::IoPlugin::<Inspect>::default(),
                io::IoPlugin::<ReadFile>::default(),
                io::IoPlugin::<ReadDirectory>::default(),
                io::IoPlugin::<Hash>::default(),
                io::IoPlugin::<Copy>::default(),
                io::IoPlugin::<Write>::default(),
                io::IoPlugin::<CleanupCapture>::default(),
                io::IoPlugin::<CreateDirectory>::default(),
                io::IoPlugin::<CreateTemporary>::default(),
            ),
            (
                lifecycle::LifecyclePlugin,
                build_binaries::BuildBinariesPlugin,
                frontend::FrontendPlugin,
                setup::SetupPlugin,
                provisioning::ProvisioningPlugin,
                keyring::KeyringPlugin,
                assemble::AssemblePlugin,
                deliver::DeliverPlugin,
            ),
            (
                chromium::ChromiumPlugin,
                helper_app::HelperAppPlugin,
                codesign::CodesignPlugin,
                notary::NotaryPlugin,
                leases::LeasesPlugin,
            ),
        ))
        .configure_sets(
            Update,
            (Stage::Collect, Stage::Decide, Stage::Submit, Stage::Finish)
                .chain()
                .in_set(JobSet::Apply)
                .after(crate::Stage::Execute),
        )
        .configure_sets(
            Update,
            (
                (
                    DecideStep::Start,
                    DecideStep::Compile,
                    DecideStep::Frontend,
                    DecideStep::Setup,
                    DecideStep::Provision,
                    DecideStep::Keyring,
                    DecideStep::Assemble,
                    DecideStep::Deliver,
                )
                    .chain(),
                (
                    DecideStep::Chromium,
                    DecideStep::HelperApp,
                    DecideStep::Codesign,
                    DecideStep::Notary,
                    DecideStep::Leases,
                    DecideStep::End,
                )
                    .chain(),
            )
                .chain()
                .in_set(Stage::Decide),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum DecideStep {
    Start,
    Compile,
    Frontend,
    Setup,
    Provision,
    Keyring,
    Assemble,
    Deliver,
    Chromium,
    HelperApp,
    Codesign,
    Notary,
    Leases,
    End,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Stage {
    Collect,
    Decide,
    Submit,
    Finish,
}

#[derive(EntityEvent)]
pub(crate) struct Requested<T: Component> {
    pub entity: Entity,
    pub context: Entity,
    pub attempt: u64,
    pub input: T,
}

#[derive(Component, Clone)]
pub(crate) struct Binaries;

#[derive(Component, Clone)]
pub(crate) struct Before {
    pub app: PathBuf,
    pub format: OsString,
    pub force: bool,
}

#[derive(Component, Clone)]
pub(crate) struct Desktop {
    pub profile: String,
}

#[derive(Component)]
pub(super) struct Fast(pub(super) bool);

#[derive(Component)]
pub(super) struct Manifest(pub(super) toml::Table);

pub(super) struct PackagerConfig(pub(super) serde_json::Value);

impl TryFrom<(&Manifest, &crate::product::ProductMetadata)> for PackagerConfig {
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn try_from(
        (manifest, product): (&Manifest, &crate::product::ProductMetadata),
    ) -> crate::Result<Self> {
        let metadata = manifest
            .0
            .get("package")
            .and_then(|value| value.get("metadata"))
            .and_then(|value| value.get("packager"))
            .ok_or("Missing packaging configuration")?;
        let mut config = serde_json::to_value(metadata)?;
        config["icons"] = serde_json::json!([product.value("VMUX_HOST_ICON")]);
        config["dmg"]["background"] = product.value("VMUX_HOST_DMG_BACKGROUND").into();
        config["macos"]["entitlements"] = product.value("VMUX_HOST_ENTITLEMENTS").into();
        config["macos"]["info-plist-path"] = product.value("VMUX_HOST_USAGE_DESCRIPTIONS").into();
        for binary in config["binaries"]
            .as_array_mut()
            .ok_or("Missing packaging binaries")?
        {
            if binary["path"] == "Vmux Service" {
                binary["path"] = product.value("VMUX_HOST_SERVICE_NAME").into();
            }
        }
        config["before-packaging-command"] = "\"$VMUX_DX_BIN\" internal package-binaries".into();
        config["before-each-package-command"] = "\"$VMUX_DX_BIN\" internal before-package".into();
        Ok(Self(config))
    }
}

#[derive(Component)]
pub(super) struct Version(pub(super) String);

#[derive(Component)]
pub(super) struct Title(pub(super) String);

#[derive(Component)]
pub(super) struct Staging(pub(super) std::sync::Arc<crate::temporary::Temporary>);

#[derive(Component)]
pub(super) struct SigningDirectory(pub(super) std::sync::Arc<crate::temporary::Temporary>);

#[derive(Component)]
pub(super) struct Keychain(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct OriginalKeychain(pub(super) OsString);

#[derive(Component)]
pub(super) struct GuardRef(pub(super) Entity);

#[derive(Component)]
#[require(CleanupPhase)]
pub(super) struct KeychainScope {
    pub(super) owner: Entity,
    pub(super) context: Entity,
    pub(super) attempt: u64,
    pub(super) directory: PathBuf,
    pub(super) environment: crate::environment::Environment,
    pub(super) lease: Option<std::sync::Arc<crate::target_lock::TargetLock>>,
}

#[derive(Component)]
pub(super) struct ReleaseKeychain;

#[derive(Component)]
pub(super) struct GuardIo(pub(super) Entity);

#[derive(Component)]
pub(super) struct Witness {
    pub(super) owner: Entity,
    pub(super) context: Entity,
}

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct Keys<'w, 's> {
    pub(super) references: Query<'w, 's, &'static GuardRef>,
    pub(super) directories: Query<'w, 's, &'static SigningDirectory>,
    pub(super) keychains: Query<'w, 's, &'static Keychain>,
}

impl Keys<'_, '_> {
    pub(super) fn entity(&self, owner: Entity) -> Option<Entity> {
        self.references.get(owner).ok().map(|reference| reference.0)
    }

    pub(super) fn directory(&self, owner: Entity) -> Option<&SigningDirectory> {
        self.directories.get(self.entity(owner)?).ok()
    }

    pub(super) fn keychain(&self, owner: Entity) -> Option<&Keychain> {
        self.keychains.get(self.entity(owner)?).ok()
    }
}

#[derive(bevy_ecs::system::SystemParam)]
pub(crate) struct Drains<'w, 's> {
    witnesses: Query<'w, 's, &'static Witness>,
    guards: Query<'w, 's, &'static KeychainScope>,
}

impl Drains<'_, '_> {
    pub(crate) fn pending(&self, context: Entity) -> bool {
        self.witnesses
            .iter()
            .any(|witness| witness.context == context)
            || self.guards.iter().any(|guard| guard.context == context)
    }
}

#[derive(Component)]
pub(super) struct Password(pub(super) String);

#[derive(Component, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum CleanupPhase {
    #[default]
    Start,
    Restore,
    Delete,
    Done,
}

#[derive(Component)]
pub(super) struct Published(pub(super) Entity);

#[derive(Component)]
pub(super) struct Observation(pub(super) Entity);

#[derive(Component)]
pub(super) struct CertificateDirectory(pub(super) std::sync::Arc<crate::temporary::Temporary>);

#[derive(Component)]
pub(super) struct Bundle(pub(super) PathBuf);

pub(super) struct RequiredBundlePaths(pub(super) Vec<String>);

impl
    From<(
        &crate::project_config::DxProjectConfig,
        &crate::product::ProductMetadata,
    )> for RequiredBundlePaths
{
    fn from(
        (project, product): (
            &crate::project_config::DxProjectConfig,
            &crate::product::ProductMetadata,
        ),
    ) -> Self {
        let app_icon = project
            .packaging
            .as_ref()
            .and_then(|pkg| pkg.app_icon_name.as_deref())
            .unwrap_or("App.icns");
        let mut required = vec![
            format!(
                "Contents/MacOS/{}",
                crate::project_config::DxProjectConfigOps(project).desktop_bin()
            ),
            "Contents/Info.plist".into(),
            format!("Contents/Resources/{app_icon}"),
            "Contents/Resources/crash_reporter.cfg".into(),
        ];
        if let Some(desktop) = project.targets.desktop.as_ref() {
            for helper in &desktop.helpers {
                required.push(format!("Contents/MacOS/{}", helper.bin));
            }
        }
        if let Some(cef) = crate::project_config::DxProjectConfigOps(project).cef() {
            required.extend(cef.required_helpers.iter().cloned());
        }
        required.extend([
            format!(
                "Contents/Library/LoginItems/{}/Contents/MacOS/{}",
                product.value("VMUX_HOST_SERVICE_BUNDLE"),
                product.value("VMUX_HOST_SERVICE_NAME")
            ),
            format!(
                "Contents/Library/LoginItems/{}/Contents/Resources/{app_icon}",
                product.value("VMUX_HOST_SERVICE_BUNDLE")
            ),
            format!(
                "Contents/Library/LaunchAgents/{}",
                product.value("VMUX_HOST_AGENT_PLIST")
            ),
        ]);
        Self(required)
    }
}

#[derive(Component)]
pub(super) struct Framework(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct CefVersion(pub(super) String);

impl CefVersion {
    pub(super) fn from_manifest(bytes: &[u8]) -> Option<Self> {
        let text = std::str::from_utf8(bytes).ok()?;
        let table = text.parse::<toml::Table>().ok()?;
        let mut parts = table.get("cef_version")?.as_str()?.split('.');
        let major = parts.next()?.parse::<u64>().ok()?;
        let minor = parts.next()?.parse::<u64>().ok()?;
        let patch = parts.next()?.parse::<u64>().ok()?;
        if parts.next().is_some() {
            return None;
        }
        let compatibility = major.checked_mul(10)?.checked_add(minor)?;
        Some(Self(format!("{compatibility}.0.{patch}")))
    }
}

#[derive(Component)]
pub(super) struct SignTarget;

#[derive(Component)]
pub(super) struct Signed;

#[derive(Component)]
pub(super) struct Mach;

#[derive(Component)]
pub(super) struct Signing;

#[derive(Component)]
pub(super) struct Identifier(pub(super) Option<String>);

#[derive(Component, Clone)]
pub(crate) struct Verify {
    pub app: PathBuf,
}

#[derive(Component, Clone)]
pub(crate) struct Web {
    pub directory: PathBuf,
}

#[derive(Component)]
#[require(Phase)]
pub(super) struct Scope {
    pub(super) context: Entity,
    pub(super) attempt: u64,
}

#[cfg(test)]
mod tests {
    use super::state::*;
    use super::*;
    use crate::Settings;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};
    use vmux_ecs::Operation;
    use vmux_ecs::Order;
    use vmux_ecs::cli::CliResult;

    #[test]
    fn removing_a_step_drains_its_worker_and_restores_the_independent_keychain() {
        let _permit = crate::testing::Permit::acquire();
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        fs::create_dir(root.join("bin")).unwrap();
        for (name, body) in [
            (
                "worker",
                "printf '%s' \"$$\" > \"$TEST_ROOT/pid.pending\" && mv \"$TEST_ROOT/pid.pending\" \"$TEST_ROOT/pid\"\nprintf started > \"$TEST_ROOT/started\"\nexec sleep 60\n",
            ),
            (
                "security",
                "pid=$(cat \"$TEST_ROOT/pid\")\nif kill -0 \"$pid\" 2>/dev/null; then exit 9; fi\nprintf '%s\\n' \"$*\" >> \"$TEST_ROOT/cleanup\"\n",
            ),
        ] {
            let path = root.join("bin").join(name);
            fs::write(&path, format!("#!/bin/sh\n{body}")).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let mut environment = crate::environment::Environment::current();
        environment.set(
            "PATH",
            format!("{}:/usr/bin:/bin", root.join("bin").display()),
        );
        environment.set("TEST_ROOT", root.as_os_str());
        let mut app = App::new();
        app.add_plugins((vmux_ecs::OperationPlugin, crate::DxPlugin));
        let context = app
            .world_mut()
            .spawn((
                crate::Accepted,
                Operation::bundle("dx.package.fixture").unwrap().running(),
                Settings(environment.clone()),
            ))
            .id();
        let step = app
            .world_mut()
            .spawn((
                Scope {
                    context,
                    attempt: 1,
                },
                Phase::Done,
                crate::Attempt(1),
                crate::Running,
                crate::Started {
                    context,
                    attempt: 1,
                },
                ChildOf(context),
            ))
            .id();
        let temporary =
            std::sync::Arc::new(crate::temporary::Temporary::create(&root, "signing").unwrap());
        let signing = temporary.path().to_owned();
        let guard = app
            .world_mut()
            .spawn((
                KeychainScope {
                    owner: step,
                    context,
                    attempt: 1,
                    directory: root.clone(),
                    environment: environment.clone(),
                    lease: None,
                },
                CleanupPhase::Start,
                SigningDirectory(temporary),
                Keychain(signing.join("signing.keychain-db")),
            ))
            .id();
        app.world_mut().entity_mut(step).insert(GuardRef(guard));
        app.world_mut().spawn((
            OriginalKeychain("/fixture/login.keychain-db".into()),
            Order(0),
            ChildOf(guard),
        ));
        app.world_mut().spawn((
            Io,
            Owner(step),
            Purpose::new(PurposeKind::Copy),
            Capture {
                environment,
                directory: root.clone(),
                program: "worker".into(),
                arguments: Vec::new(),
            },
            Operation::bundle("dx.package.io").unwrap(),
            ChildOf(step),
        ));
        let deadline = Instant::now() + Duration::from_secs(10);
        while !root.join("started").exists() {
            app.update();
            assert!(Instant::now() < deadline, "native worker did not start");
            std::thread::sleep(Duration::from_millis(5));
        }
        app.world_mut().entity_mut(step).despawn();
        assert!(app.world().get::<CliResult>(context).is_none());
        loop {
            app.update();
            if app.world().get::<CliResult>(context).is_some() {
                break;
            };
            assert!(Instant::now() < deadline, "keychain cleanup did not drain");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(matches!(
            app.world().get::<CliResult>(context),
            Some(CliResult(Err(_)))
        ));
        let calls = fs::read_to_string(root.join("cleanup")).unwrap();
        assert!(calls.starts_with("list-keychains -d user -s /fixture/login.keychain-db\n"));
        assert!(
            calls
                .lines()
                .last()
                .unwrap()
                .starts_with("delete-keychain ")
        );
        assert!(!signing.exists());
        assert!(app.world().get_entity(guard).is_err());
    }
}

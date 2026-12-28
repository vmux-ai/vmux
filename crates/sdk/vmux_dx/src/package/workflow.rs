use std::fs::Metadata;
use std::marker::PhantomData;
use std::path::PathBuf;
use std::process::Output;
use std::str;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{CreatedAt, JobWake, OperationState};
use vmux_job::{
    BlockingSubmit, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning, CancelToken,
    JobSet, Lane,
};

use crate::PendingDrain;
use crate::debug::jobs::{Flight, Guard};
use crate::execution::Failure;
use crate::package::storage::Payload;
use crate::package::storage::cli_jobs::{CreateTemporary, Directory as TemporaryDirectory};
use crate::package::storage::package_jobs::{Copy, Fingerprint, Hash, Write};
use crate::storage_runtime::jobs::{
    Capture, DirectoryEntries, Done, FileBytes, Inspect, PathMetadata, ReadDirectory, ReadFile,
    ToolOutput,
};
use crate::temporary::Temporary;
use crate::tooling::jobs::CreateDirectory;
use queries::Loans;
use state::{AcceptedIo, Failed, Io, Optional, Owner, Received, Submitted};

pub(crate) use model::{Before, Binaries, Desktop, Requested, Verify, Web};
use model::{
    Bundle, CertificateDirectory, CleanupPhase, Fast, Framework, GuardIo, GuardRef, Identifier,
    Keychain, KeychainScope, Mach, Manifest, Observation, OriginalKeychain, PackagerConfig,
    Password, Published, ReleaseKeychain, Scope, SignTarget, Signed, Signing, SigningDirectory,
    Staging, Title, Version, Witness,
};

mod assemble;
mod build_binaries;
mod chromium;
mod codesign;
mod deliver;
mod frontend;
mod helper_app;
mod keyring;
mod leases;
mod lifecycle;
mod model;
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
                BlockingTaskPlugin::<Outcome<Capture, Output>>::default(),
                BlockingTaskPlugin::<Outcome<Inspect, Option<Metadata>>>::default(),
                BlockingTaskPlugin::<Outcome<ReadFile, Vec<u8>>>::default(),
                BlockingTaskPlugin::<Outcome<ReadDirectory, Vec<(PathBuf, Metadata)>>>::default(),
                BlockingTaskPlugin::<Outcome<Hash, String>>::default(),
                BlockingTaskPlugin::<Outcome<Copy, ()>>::default(),
                BlockingTaskPlugin::<Outcome<Write, ()>>::default(),
                BlockingTaskPlugin::<Outcome<CreateDirectory, ()>>::default(),
                BlockingTaskPlugin::<Outcome<CreateTemporary, Arc<Temporary>>>::default(),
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
        )
        .add_systems(
            Update,
            (
                collect::<Capture, Output, ToolOutput>,
                collect::<Inspect, Option<Metadata>, PathMetadata>,
                collect::<ReadFile, Vec<u8>, FileBytes>,
                collect::<ReadDirectory, Vec<(PathBuf, Metadata)>, DirectoryEntries>,
                collect::<Hash, String, Fingerprint>,
                collect::<Copy, (), Done>,
                collect::<Write, (), Done>,
                collect::<CreateDirectory, (), Done>,
                collect::<CreateTemporary, Arc<Temporary>, TemporaryDirectory>,
            )
                .in_set(Stage::Collect),
        )
        .add_systems(
            Update,
            (
                submit::<Capture, Output>,
                submit::<Inspect, Option<Metadata>>,
                submit::<ReadFile, Vec<u8>>,
                submit::<ReadDirectory, Vec<(PathBuf, Metadata)>>,
                submit::<Hash, String>,
                submit::<Copy, ()>,
                submit::<Write, ()>,
                submit::<CreateDirectory, ()>,
                submit::<CreateTemporary, Arc<Temporary>>,
            )
                .in_set(Stage::Submit),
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

#[derive(SystemParam)]
struct Keys<'w, 's> {
    references: Query<'w, 's, &'static GuardRef>,
    directories: Query<'w, 's, &'static SigningDirectory>,
    keychains: Query<'w, 's, &'static Keychain>,
}

impl Keys<'_, '_> {
    fn entity(&self, owner: Entity) -> Option<Entity> {
        self.references.get(owner).ok().map(|reference| reference.0)
    }

    fn directory(&self, owner: Entity) -> Option<&SigningDirectory> {
        self.directories.get(self.entity(owner)?).ok()
    }

    fn keychain(&self, owner: Entity) -> Option<&Keychain> {
        self.keychains.get(self.entity(owner)?).ok()
    }
}

#[derive(Component)]
pub(super) struct CefVersion(pub(super) String);

impl CefVersion {
    pub(super) fn from_manifest(bytes: &[u8]) -> Option<Self> {
        let text = str::from_utf8(bytes).ok()?;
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
struct SubmittedParent(Entity);

#[derive(Component)]
struct Outcome<J, V> {
    result: Result<V, Failure>,
    _guard: Arc<Guard>,
    _job: PhantomData<fn() -> J>,
}

fn collect<J, V, D>(
    results: Query<
        (
            Entity,
            &Owner,
            &ChildOf,
            &SubmittedParent,
            Option<&Outcome<J, V>>,
            Option<&BlockingTaskFailed<Outcome<J, V>>>,
        ),
        (
            Or<(With<Outcome<J, V>>, With<BlockingTaskFailed<Outcome<J, V>>>)>,
            Without<Received>,
        ),
    >,
    inputs: Query<&AcceptedIo>,
    scopes: Query<&Scope>,
    failures: Query<(), With<Failed>>,
    optional: Query<(), With<Optional>>,
    mut commands: Commands,
) where
    J: Component,
    V: Send + Sync + 'static + Clone,
    D: Component + From<V>,
{
    for (entity, owner, parent, submitted_parent, outcome, failed) in &results {
        let current = inputs.get(entity).is_ok_and(|input| {
            scopes
                .get(owner.0)
                .is_ok_and(|scope| scope.context == input.context && scope.attempt == input.attempt)
        });
        if !current || parent.parent() != owner.0 || submitted_parent.0 != parent.parent() {
            commands
                .entity(entity)
                .insert((Received, OperationState::Canceled))
                .try_remove::<(Outcome<J, V>, BlockingTaskFailed<Outcome<J, V>>)>();
            continue;
        }
        let result = match (outcome, failed) {
            (Some(outcome), _) => outcome.result.clone(),
            (None, Some(failed)) => Err(Failure::message(failed.error.to_string())),
            (None, None) => continue,
        };
        match result {
            Ok(value) => {
                commands.entity(entity).insert(D::from(value));
            }
            Err(error) => {
                if !optional.contains(entity) && !failures.contains(owner.0) {
                    commands.entity(owner.0).insert(Failed(error));
                }
            }
        }
        commands
            .entity(entity)
            .insert((Received, OperationState::Succeeded))
            .try_remove::<(Outcome<J, V>, BlockingTaskFailed<Outcome<J, V>>)>();
    }
}

fn submit<J, V>(
    pending: Query<
        (Entity, &Owner, &ChildOf, &J),
        (
            With<Io>,
            Without<Submitted>,
            Without<BlockingTaskRunning<Outcome<J, V>>>,
        ),
    >,
    loans: Loans,
    scopes: Query<&Scope>,
    failures: Query<(), With<Failed>>,
    wake: Res<JobWake>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) where
    J: Component + Clone,
    V: Send + Sync + 'static,
    Payload<V>: TryFrom<(J, CancelToken), Error = Failure>,
{
    let Loans {
        staging,
        keys,
        certificates,
        targets: loans,
        ..
    } = loans;
    for (entity, owner, parent, job) in &pending {
        let Ok(scope) = scopes.get(owner.0) else {
            continue;
        };
        if failures.contains(owner.0) {
            continue;
        };
        let loan = loans.get(scope.context).ok().map(|lease| lease.0.clone());
        let mut temporary = Vec::new();
        if let Ok(value) = staging.get(owner.0) {
            temporary.push(value.0.clone());
        }
        if let Some(value) = keys.directory(owner.0) {
            temporary.push(value.0.clone());
        }
        if let Ok(value) = certificates.get(owner.0) {
            temporary.push(value.0.clone());
        }
        let complete = Arc::new(AtomicBool::new(false));
        let flight = Flight(complete.clone());
        let guard = Arc::new(Guard::new(loan, temporary, complete, wake.0.clone(), None));
        let job = job.clone();
        if !submit.spawn_with_cancel(entity, Lane::Process, move |cancel| Outcome::<J, V> {
            result: Payload::<V>::try_from((job, cancel)).map(|value| value.0),
            _guard: guard,
            _job: PhantomData,
        }) {
            continue;
        }
        commands.spawn((
            Witness {
                owner: owner.0,
                context: scope.context,
            },
            PendingDrain {
                context: scope.context,
            },
            flight.clone(),
            Name::new("Native package IO"),
            CreatedAt::now(),
        ));
        commands.entity(entity).insert((
            Submitted,
            SubmittedParent(parent.parent()),
            AcceptedIo {
                context: scope.context,
                attempt: scope.attempt,
            },
            flight,
            OperationState::Running,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::state::*;
    use super::*;
    use crate::Settings;
    use crate::storage_runtime::jobs::Capture;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};
    use vmux_ecs::OperationBundle;
    use vmux_ecs::Order;
    use vmux_ecs::cli::CliOutcome;
    use vmux_ecs::time::TimePlugin;

    #[test]
    fn removing_a_step_drains_its_worker_and_restores_the_independent_keychain() {
        let _permit = crate::package::testing::Permit::acquire();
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
        app.add_plugins((
            TimePlugin,
            vmux_ecs::OperationPlugin,
            crate::DxPlugin,
            crate::package::PackageWorkflowPlugin,
        ));
        let context = app
            .world_mut()
            .spawn((
                crate::Accepted,
                OperationBundle::try_new("dx.package.fixture")
                    .unwrap()
                    .running(),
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
                crate::PendingDrain { context },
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
            OperationBundle::try_new("dx.package.io").unwrap(),
            ChildOf(step),
        ));
        let deadline = Instant::now() + Duration::from_secs(10);
        while !root.join("started").exists() {
            app.update();
            assert!(Instant::now() < deadline, "native worker did not start");
            std::thread::sleep(Duration::from_millis(5));
        }
        app.world_mut().entity_mut(step).despawn();
        assert!(app.world().get::<CliOutcome>(context).is_none());
        loop {
            app.update();
            if app.world().get::<CliOutcome>(context).is_some() {
                break;
            };
            assert!(Instant::now() < deadline, "keychain cleanup did not drain");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(matches!(
            app.world().get::<CliOutcome>(context),
            Some(CliOutcome(Err(_)))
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

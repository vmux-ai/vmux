use std::fs::Metadata;
use std::marker::PhantomData;
use std::path::PathBuf;
use std::process::Output;
use std::str;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{CreatedAt, JobWake, OperationState};
use vmux_job::{
    CancelToken, JobSet, Lane, WorkerRuntime, WorkerTaskFailed, WorkerTaskPlugin,
    WorkerTaskRunning, WorkerTaskSpawned,
};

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
use crate::{Lease, PendingDrain};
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
                WorkerTaskPlugin::<Outcome<Capture, Output>>::default(),
                WorkerTaskPlugin::<Outcome<Inspect, Option<Metadata>>>::default(),
                WorkerTaskPlugin::<Outcome<ReadFile, Vec<u8>>>::default(),
                WorkerTaskPlugin::<Outcome<ReadDirectory, Vec<(PathBuf, Metadata)>>>::default(),
                WorkerTaskPlugin::<Outcome<Hash, String>>::default(),
                WorkerTaskPlugin::<Outcome<Copy, ()>>::default(),
                WorkerTaskPlugin::<Outcome<Write, ()>>::default(),
                WorkerTaskPlugin::<Outcome<CreateDirectory, ()>>::default(),
                WorkerTaskPlugin::<Outcome<CreateTemporary, Arc<Temporary>>>::default(),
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

#[derive(Component)]
pub(super) struct CefVersion(pub(super) String);

impl TryFrom<&[u8]> for CefVersion {
    type Error = ();

    fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
        let text = str::from_utf8(bytes).map_err(|_| ())?;
        let table = text.parse::<toml::Table>().map_err(|_| ())?;
        let mut parts = table
            .get("cef_version")
            .and_then(toml::Value::as_str)
            .ok_or(())?
            .split('.');
        let major = parts.next().ok_or(())?.parse::<u64>().map_err(|_| ())?;
        let minor = parts.next().ok_or(())?.parse::<u64>().map_err(|_| ())?;
        let patch = parts.next().ok_or(())?.parse::<u64>().map_err(|_| ())?;
        if parts.next().is_some() {
            return Err(());
        }
        let compatibility = major
            .checked_mul(10)
            .and_then(|value| value.checked_add(minor))
            .ok_or(())?;
        Ok(Self(format!("{compatibility}.0.{patch}")))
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
            Option<&WorkerTaskFailed<Outcome<J, V>>>,
        ),
        (
            Or<(With<Outcome<J, V>>, With<WorkerTaskFailed<Outcome<J, V>>>)>,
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
                .try_remove::<(Outcome<J, V>, WorkerTaskFailed<Outcome<J, V>>)>();
            continue;
        }
        let result = match (outcome, failed) {
            (Some(outcome), _) => outcome.result.clone(),
            (None, Some(failed)) => Err(Failure::from(failed.error.to_string())),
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
            .try_remove::<(Outcome<J, V>, WorkerTaskFailed<Outcome<J, V>>)>();
    }
}

fn submit<J, V>(
    pending: Query<
        (Entity, &Owner, &ChildOf, &J),
        (
            With<Io>,
            Without<Submitted>,
            Without<WorkerTaskRunning<Outcome<J, V>>>,
        ),
    >,
    scopes: Query<
        (
            &Scope,
            Option<&Staging>,
            Option<&GuardRef>,
            Option<&CertificateDirectory>,
        ),
        Without<Failed>,
    >,
    directories: Query<&SigningDirectory>,
    loans: Query<&Lease>,
    wake: Res<JobWake>,
    runtime: Res<WorkerRuntime>,
    mut commands: Commands,
) where
    J: Component + Clone,
    V: Send + Sync + 'static,
    Payload<V>: TryFrom<(J, CancelToken), Error = Failure>,
{
    for (entity, owner, parent, job) in &pending {
        let Ok((scope, staging, guard_ref, certificate)) = scopes.get(owner.0) else {
            continue;
        };
        let loan = loans.get(scope.context).ok().map(|lease| lease.0.clone());
        let mut temporary = Vec::new();
        if let Some(value) = staging {
            temporary.push(value.0.clone());
        }
        if let Some(value) = guard_ref.and_then(|reference| directories.get(reference.0).ok()) {
            temporary.push(value.0.clone());
        }
        if let Some(value) = certificate {
            temporary.push(value.0.clone());
        }
        let complete = Arc::new(AtomicBool::new(false));
        let flight = Flight(complete.clone());
        let guard = Arc::new(Guard::from((
            loan,
            temporary,
            complete,
            wake.0.clone(),
            None,
        )));
        let job = job.clone();
        if !WorkerTaskSpawned::from((
            &*runtime,
            Some(&*wake),
            &mut commands,
            entity,
            Lane::Process,
            move |cancel: CancelToken| Outcome::<J, V> {
                result: Payload::<V>::try_from((job, cancel)).map(|value| value.0),
                _guard: guard,
                _job: PhantomData,
            },
        ))
        .0
        {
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
            CreatedAt(vmux_ecs::UnixMillis::now().0),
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
    use crate::package::testing::Permit;
    use crate::storage_runtime::jobs::Capture;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::thread;
    use std::time::{Duration, Instant};
    use vmux_ecs::OperationBundle;
    use vmux_ecs::Order;
    use vmux_ecs::cli::CliOutcome;
    use vmux_ecs::time::TimePlugin;

    #[test]
    fn removing_a_step_drains_its_worker_and_restores_the_independent_keychain() {
        let _permit = Permit::acquire();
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
        let mut environment = crate::environment::Environment::default();
        environment.values.insert(
            ("PATH").into(),
            (format!("{}:/usr/bin:/bin", root.join("bin").display())).into(),
        );
        environment
            .values
            .insert(("TEST_ROOT").into(), (root.as_os_str()).into());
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
            Arc::new(crate::temporary::Temporary::try_from((&root, "signing")).unwrap());
        let signing = temporary.path.to_owned();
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
            Purpose::from(PurposeKind::Copy),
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
            thread::sleep(Duration::from_millis(5));
        }
        app.world_mut().entity_mut(step).despawn();
        assert!(app.world().get::<CliOutcome>(context).is_none());
        loop {
            app.update();
            if app.world().get::<CliOutcome>(context).is_some() {
                break;
            };
            assert!(Instant::now() < deadline, "keychain cleanup did not drain");
            thread::sleep(Duration::from_millis(5));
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

use crate::Settings;
use crate::ci::runtime::io::fs::Print;
use crate::environment::Environment;
use crate::signals::Signals;
use bevy_app::{App, PreStartup, Update};
use bevy_ecs::prelude::*;
use io::{CiIoPlugin, Failed, Flight, Guard, Owner, PendingGuard};
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::task::Waker;
use std::thread;
use std::time::Duration;
use vmux_ecs::JobWake;
use vmux_ecs::cli::{CliInvocation, CliOutcome, CliWake};
use vmux_ecs::{CreatedAt, Cwd, OperationBundle, OperationState, Order};
use vmux_feature::manifest::FeaturePlugin;
use vmux_job::JobSet;
mod artifact;
mod cache;
mod checks;
pub(crate) mod io;
mod plan;
mod retention;
mod sdk;
mod sources;
#[cfg(test)]
mod tests;
mod workflow;
pub struct CiPlugin;
impl bevy_app::Plugin for CiPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((FeaturePlugin::new(Feature::MANIFEST), CiIoPlugin))
            .add_plugins((
                plan::CiPlanPlugin,
                artifact::CiArtifactPlugin,
                sources::CiSourcesPlugin,
                cache::CiCachePlugin,
                checks::CiChecksPlugin,
                sdk::CiSdkPlugin,
                retention::CiRetentionPlugin,
            ))
            .configure_sets(
                Update,
                (Stage::Admit, Stage::Step).chain().before(JobSet::Submit),
            )
            .add_systems(PreStartup, initialize)
            .add_systems(Update, (admit, cancel).chain().in_set(Stage::Admit))
            .add_systems(
                Update,
                (cancel, failures, finish).chain().after(JobSet::Apply),
            );
    }
}
pub struct CiRun(pub CliInvocation);

impl TryFrom<Vec<OsString>> for CiRun {
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn try_from(mut arguments: Vec<OsString>) -> crate::Result<Self> {
        if arguments.is_empty() {
            return Err("Usage: vmux-ci <operation> [arguments]".into());
        }
        let name = arguments
            .remove(0)
            .into_string()
            .map_err(|_| "CI operation must be UTF-8")?;
        if name.starts_with('-')
            || !name
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte == b'-')
        {
            return Err("Invalid CI operation".into());
        }
        let mut values = BTreeMap::new();
        values.insert("forward".into(), arguments);
        Ok(Self(CliInvocation {
            command: format!("dx.ci.{name}"),
            arguments: values,
        }))
    }
}

impl CiRun {
    pub fn execute(self) -> crate::Result<u8> {
        let mut app = App::new();
        let wake = Arc::new(CliWake::current());
        app.insert_resource(Signals::install()?)
            .insert_resource(JobWake(Waker::from(wake)))
            .add_plugins((
                vmux_ecs::time::TimePlugin,
                vmux_ecs::OperationPlugin,
                vmux_job::JobsPlugin,
                vmux_feature::RegistryPlugin,
                CiPlugin,
            ));
        let entity = app.world_mut().spawn(self.0).id();
        loop {
            app.update();
            if let Some(result) = app.world_mut().entity_mut(entity).take::<CliOutcome>() {
                return result.0.map_err(Into::into);
            }
            thread::park_timeout(Duration::from_millis(5));
        }
    }
}
#[vmux_feature::manifest("runtime/vmux.ron")]
pub struct Feature;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Stage {
    Admit,
    Step,
}
#[derive(Component)]
struct Input {
    root: PathBuf,
    environment: Environment,
}
#[derive(Component)]
struct Root;
#[derive(Component, Clone)]
struct Context {
    root: PathBuf,
}
#[derive(Component, Default)]
struct Sequence(u32);
#[derive(Component)]
struct Completed(Result<u8, String>);

impl From<String> for Completed {
    fn from(error: String) -> Self {
        Self(Err(error))
    }
}

impl From<&str> for Completed {
    fn from(error: &str) -> Self {
        Self(Err(error.to_owned()))
    }
}

#[derive(bevy_ecs::query::QueryFilter)]
struct ActiveRoot {
    _root: With<Root>,
    _pending: Without<Completed>,
}

#[derive(bevy_ecs::query::QueryData)]
#[query_data(mutable)]
struct CiStepInvocation {
    entity: Entity,
    invocation: &'static CliInvocation,
    context: &'static Context,
    settings: &'static Settings,
    sequence: &'static mut Sequence,
}
#[cfg(test)]
#[derive(Component)]
struct Emission(Vec<u8>);
type ReadRow<T> = (
    &'static Owner,
    &'static ChildOf,
    &'static Order,
    &'static OperationState,
    Option<&'static T>,
);

type ReadFilter<S> = (With<S>, Without<Root>);

struct PendingRead(bool);

impl<T: Component, S: Component> From<(&Query<'_, '_, ReadRow<T>, ReadFilter<S>>, Entity)>
    for PendingRead
{
    fn from((captures, root): (&Query<'_, '_, ReadRow<T>, ReadFilter<S>>, Entity)) -> Self {
        for (owner, parent, _, state, data) in captures {
            if owner.0 == root
                && (parent.parent() != root
                    || *state != OperationState::Succeeded
                    || data.is_none())
            {
                return Self(true);
            }
        }
        Self(false)
    }
}

struct LatestRead<'a, T>(Option<&'a T>);

impl<'a, T: Component, S: Component> From<(&'a Query<'_, '_, ReadRow<T>, ReadFilter<S>>, Entity)>
    for LatestRead<'a, T>
{
    fn from((captures, root): (&'a Query<'_, '_, ReadRow<T>, ReadFilter<S>>, Entity)) -> Self {
        let mut latest = None;
        for (owner, parent, order, state, data) in captures {
            if owner.0 != root {
                continue;
            }
            if latest
                .as_ref()
                .is_none_or(|(previous, _, _, _)| order.0 > *previous)
            {
                latest = Some((order.0, parent, state, data));
            }
        }
        let Some((_, parent, state, data)) = latest else {
            return Self(None);
        };
        if parent.parent() != root || *state != OperationState::Succeeded {
            return Self(None);
        }
        Self(data)
    }
}
#[derive(Bundle)]
struct IoRequest<J: Component, T: Component> {
    job: J,
    guard: PendingGuard,
    flight: Flight,
    owner: Owner,
    parent: ChildOf,
    order: Order,
    slot: T,
    operation: OperationBundle,
}

impl<J: Component, T: Component> From<(Entity, &mut Sequence, J, T)> for IoRequest<J, T> {
    fn from((root, sequence, job, slot): (Entity, &mut Sequence, J, T)) -> Self {
        sequence.0 += 1;
        let pending = Arc::new(AtomicBool::new(true));
        let guard = Arc::new(Guard::new(pending.clone()));
        Self {
            job,
            guard: PendingGuard(guard),
            flight: Flight(pending),
            owner: Owner(root),
            parent: ChildOf(root),
            order: Order(sequence.0),
            slot,
            operation: OperationBundle::try_new("dx.ci.io")
                .unwrap_or_else(|_| OperationBundle::named("dx.ci.io"))
                .running(),
        }
    }
}

#[derive(Bundle)]
struct IoEmit<T: Component> {
    request: IoRequest<Print, T>,
    #[cfg(test)]
    emission: Emission,
}

impl<T: Component> From<(Entity, &mut Sequence, Print, T)> for IoEmit<T> {
    fn from((root, sequence, job, slot): (Entity, &mut Sequence, Print, T)) -> Self {
        #[cfg(test)]
        let emission = Emission(job.0.clone());
        Self {
            request: IoRequest::from((root, sequence, job, slot)),
            #[cfg(test)]
            emission,
        }
    }
}
struct ForwardArgs<'a>(&'a [OsString]);

impl<'a> From<&'a CliInvocation> for ForwardArgs<'a> {
    fn from(invocation: &'a CliInvocation) -> Self {
        Self(
            invocation
                .arguments
                .get("forward")
                .map(Vec::as_slice)
                .unwrap_or_default(),
        )
    }
}

struct EnvText(String);

impl TryFrom<(&Environment, &str)> for EnvText {
    type Error = String;

    fn try_from((environment, key): (&Environment, &str)) -> Result<Self, String> {
        environment
            .get(key)
            .and_then(OsStr::to_str)
            .filter(|value| !value.is_empty())
            .map(|value| Self(value.to_string()))
            .ok_or_else(|| format!("Missing {key}"))
    }
}
fn initialize(input: Query<&Input>, mut commands: Commands) {
    if !input.is_empty() {
        return;
    }
    if let Ok(root) = std::env::current_dir() {
        commands.spawn((
            Name::new("CI input"),
            Input {
                root,
                environment: Environment::current(),
            },
        ));
    }
}
fn admit(
    invocations: Query<
        '_,
        '_,
        (Entity, &'static CliInvocation),
        (Without<Root>, Without<CliOutcome>),
    >,
    input: Query<&Input>,
    mut commands: Commands,
) {
    let Ok(input) = input.single() else {
        return;
    };
    for (entity, invocation) in &invocations {
        if !invocation.command.starts_with("dx.ci.") {
            continue;
        }
        let recognized = Feature::MANIFEST
            .manifest()
            .cli
            .as_ref()
            .is_some_and(|cli| {
                cli.commands.iter().any(|root| {
                    root.commands
                        .iter()
                        .any(|operation| operation.id == invocation.command)
                })
            });
        if !recognized {
            commands
                .entity(entity)
                .insert(CliOutcome(Err("Unknown CI operation".into())));
            continue;
        }
        let root = vmux_ecs::cli::CliArgOsValue::from((invocation, "root"))
            .0
            .map(PathBuf::from)
            .unwrap_or_else(|| input.root.clone());
        let Ok(operation) = OperationBundle::try_new(&invocation.command) else {
            commands
                .entity(entity)
                .insert(CliOutcome(Err("Invalid CI operation".into())));
            continue;
        };
        commands.entity(entity).insert((
            Root,
            Context { root: root.clone() },
            Settings(input.environment.clone()),
            Sequence::default(),
            Cwd(root),
            CreatedAt::now(),
            Name::new(invocation.command.clone()),
            operation.running(),
        ));
    }
}
fn cancel(
    roots: Query<'_, '_, (Entity, &'static OperationState, Option<&'static Completed>), With<Root>>,
    children: Query<'_, '_, (Entity, &'static Owner, &'static OperationState)>,
    mut commands: Commands,
) {
    for (root, state, complete) in &roots {
        let canceled = *state == OperationState::Canceled
            || crate::platform::SignalPending::from(()).0.is_some();
        let failed = complete.is_some_and(|complete| complete.0.is_err());
        if !canceled && !failed {
            continue;
        }
        if canceled {
            commands
                .entity(root)
                .insert(Completed(Err("CI operation canceled".into())));
        }
        for (entity, owner, state) in &children {
            if owner.0 == root && matches!(state, OperationState::Pending | OperationState::Running)
            {
                commands.entity(entity).insert(OperationState::Canceled);
            }
        }
    }
}
fn failures(
    failures: Query<
        '_,
        '_,
        (
            &'static Owner,
            Option<&'static ChildOf>,
            Option<&'static Failed>,
            &'static OperationState,
        ),
    >,
    roots: Query<'_, '_, Option<&'static Completed>, (With<Root>, Without<CliOutcome>)>,
    mut commands: Commands,
) {
    for (owner, parent, failure, state) in &failures {
        match roots.get(owner.0) {
            Ok(Some(complete)) if complete.0.is_err() => continue,
            Err(_) => continue,
            _ => {}
        }
        if parent.map(ChildOf::parent) != Some(owner.0) {
            commands
                .entity(owner.0)
                .insert(Completed(Err("CI IO ownership changed".into())));
        } else if let Some(failure) = failure {
            commands
                .entity(owner.0)
                .insert(Completed(Err(failure.0.clone())));
        } else if *state == OperationState::Canceled {
            commands
                .entity(owner.0)
                .insert(Completed(Err("CI IO canceled".into())));
        }
    }
}
fn finish(
    roots: Query<'_, '_, (Entity, &'static Completed), (With<Root>, Without<CliOutcome>)>,
    flights: Query<'_, '_, (&'static Owner, &'static Flight)>,
    mut commands: Commands,
) {
    for (root, complete) in &roots {
        if flights.iter().any(|(owner, flight)| {
            owner.0 == root && flight.0.load(std::sync::atomic::Ordering::Acquire)
        }) {
            continue;
        }
        let state = if complete.0.is_ok() {
            OperationState::Succeeded
        } else {
            OperationState::Failed
        };
        commands
            .entity(root)
            .insert((CliOutcome(complete.0.clone()), state));
    }
}

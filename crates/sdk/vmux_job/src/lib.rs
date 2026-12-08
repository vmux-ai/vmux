use std::any::Any;
use std::marker::PhantomData;

use bevy_app::{App, PostUpdate, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_ecs::world::DeferredWorld;
use vmux_ecs::{
    Active, Operation, OperationAdmitted, OperationBundle, OperationPlugin, OperationPolicy,
    OperationSet, OperationState, OperationTarget,
};

pub use blocking::{
    BlockingCancellation, BlockingPool, BlockingRuntime, BlockingRuntimeOps, BlockingTask,
    CancellationGroup, CancellationParticipant, Lane, SpawnError,
};
pub use plugin::{JobList, JobPlugin};
pub use vmux_ecs::JobWake;

pub mod blocking;
mod plugin;
#[cfg(all(test, not(target_family = "wasm")))]
mod tests;

#[vmux_ecs::plugin(requires(OperationPlugin), resources(BlockingRuntime), configure)]
pub struct JobsPlugin;

impl JobsPlugin {
    fn configure(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (JobSet::Submit, JobSet::Collect, JobSet::Apply)
                .chain()
                .after(OperationSet::Admit),
        )
        .configure_sets(PostUpdate, JobSet::Cleanup);
    }
}

#[derive(Resource)]
pub(crate) struct RegisteredJob<J: Job>(PhantomData<fn() -> J>);

pub(crate) struct JobRegistration<J: Job>(PhantomData<fn() -> J>);

impl<J: Job> JobRegistration<J> {
    pub(crate) fn ensure(app: &mut App) {
        if app.world().contains_resource::<RegisteredJob<J>>() {
            return;
        }
        app.insert_resource(RegisteredJob::<J>(PhantomData))
            .add_message::<JobReady<J>>()
            .add_observer(retire::<J>)
            .add_systems(
                Update,
                (cancel::<J>, accept::<J>, submit::<J>)
                    .chain()
                    .in_set(JobSet::Submit),
            )
            .add_systems(Update, collect::<J>.in_set(JobSet::Collect))
            .add_systems(
                PostUpdate,
                (cancel::<J>, cleanup::<J>).chain().in_set(JobSet::Cleanup),
            )
            .add_systems(PostUpdate, wake::<J>.after(JobSet::Cleanup));
    }
}

pub trait Job: Clone + Send + Sync + 'static {
    type Output: Send + Sync + 'static;

    fn run(self) -> Self::Output;

    fn lane(&self) -> Lane {
        Lane::Short
    }
}

#[vmux_ecs::system_set]
pub enum JobSet {
    Submit,
    Collect,
    Apply,
    Cleanup,
}

#[derive(Component)]
#[component(immutable, on_insert = wake_request)]
pub struct JobRequest<J: Job>(pub J);

fn wake_request(world: DeferredWorld, _context: HookContext) {
    if let Some(wake) = world.get_resource::<JobWake>() {
        wake.wake();
    }
}

#[derive(Component)]
pub struct JobResult<J: Job>(pub Result<J::Output, String>);

#[derive(Message)]
pub struct JobReady<J: Job> {
    pub entity: Entity,
    marker: PhantomData<fn() -> J>,
}

impl<J: Job> JobReady<J> {
    fn of(entity: Entity) -> Self {
        Self {
            entity,
            marker: PhantomData,
        }
    }
}

#[derive(Component)]
struct JobRunning<J: Job> {
    task: BlockingTask<J::Output>,
    canceled: bool,
}

#[derive(Component)]
#[component(immutable)]
struct CapturedJob<J: Job> {
    input: J,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    owner: JobOwner<J>,
}

#[derive(Component)]
pub struct JobCapture;

#[derive(SystemParam)]
pub struct ActiveJobCaptures<'w, 's> {
    captures: Query<'w, 's, &'static OperationTarget, With<JobCapture>>,
}

impl ActiveJobCaptures<'_, '_> {
    pub fn contains(&self, operation: Entity) -> bool {
        self.captures
            .iter()
            .any(|target| target.entity() == operation)
    }

    pub fn count(&self) -> usize {
        self.captures.iter().count()
    }

    pub fn is_empty(&self) -> bool {
        self.captures.is_empty()
    }
}

#[derive(Component)]
#[component(immutable)]
struct JobSubmitted<J: Job> {
    task: Entity,
    marker: PhantomData<fn() -> J>,
}

#[derive(Component)]
#[component(immutable)]
pub struct JobOwner<J: Job> {
    owner: Option<Entity>,
    marker: PhantomData<fn() -> J>,
}

impl<J: Job> JobOwner<J> {
    fn of(parent: Option<&ChildOf>) -> Self {
        Self {
            owner: parent.map(ChildOf::parent),
            marker: PhantomData,
        }
    }
}

pub struct JobOwnerOps<'a, J: Job>(pub &'a JobOwner<J>);

impl<J: Job> JobOwnerOps<'_, J> {
    pub fn accepts(self, parent: Option<&ChildOf>) -> bool {
        parent.map(ChildOf::parent) == self.0.owner
    }
}

type PendingJobs<'w, 's, J> = Query<
    'w,
    's,
    (
        Entity,
        &'static JobRequest<J>,
        Option<&'static ChildOf>,
        &'static OperationState,
        Option<&'static JobOwner<J>>,
        Option<&'static OperationPolicy>,
        Has<OperationAdmitted>,
    ),
    (
        With<Operation>,
        Without<JobSubmitted<J>>,
        Without<JobResult<J>>,
    ),
>;

type RunningJobs<'w, 's, J> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut JobRunning<J>,
        &'static CapturedJob<J>,
        Option<&'static OperationTarget>,
    ),
    With<Operation>,
>;

type CapturedJobs<'w, 's, J> = Query<
    'w,
    's,
    (
        Entity,
        &'static CapturedJob<J>,
        Option<&'static OperationTarget>,
    ),
    (With<Operation>, Without<JobRunning<J>>),
>;

type RequestingJobs<'w, 's, J> = Query<
    'w,
    's,
    (
        &'static OperationState,
        &'static JobSubmitted<J>,
        Option<&'static ChildOf>,
    ),
    With<Operation>,
>;

type OwnedJobs<'w, 's, J> = Query<
    'w,
    's,
    (
        Entity,
        &'static JobOwner<J>,
        Option<&'static ChildOf>,
        &'static OperationState,
        Option<&'static JobSubmitted<J>>,
    ),
    With<Operation>,
>;

type CompletedJobs<'w, 's, J> = Query<
    'w,
    's,
    (Entity, &'static OperationState),
    (
        With<Operation>,
        Or<(
            With<JobRequest<J>>,
            With<JobSubmitted<J>>,
            With<JobResult<J>>,
        )>,
    ),
>;

fn accept<J: Job>(requests: PendingJobs<J>, mut commands: Commands) {
    for (entity, request, parent, state, owner, policy, admitted) in &requests {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        if policy == Some(&OperationPolicy::SerializePerTarget) && !admitted {
            continue;
        }
        if let Some(owner) = owner {
            if !JobOwnerOps(owner).accepts(parent) {
                continue;
            }
        } else {
            commands.entity(entity).insert(JobOwner::<J>::of(parent));
        }
        let native = commands
            .spawn((
                OperationBundle::named("native-blocking-job"),
                Name::new("Native blocking job"),
                Active,
                OperationTarget::new(entity),
                CapturedJob {
                    input: request.0.clone(),
                    owner: JobOwner::of(parent),
                },
                JobCapture,
            ))
            .id();
        commands.entity(entity).insert(JobSubmitted::<J> {
            task: native,
            marker: PhantomData,
        });
    }
}

fn submit<J: Job>(
    captured: CapturedJobs<J>,
    requests: RequestingJobs<J>,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut ready: MessageWriter<JobReady<J>>,
    mut commands: Commands,
) {
    for (native, captured, target) in &captured {
        let Some(target) = target else {
            commands.entity(native).try_despawn();
            continue;
        };
        let owner = target.entity();
        let accepted = match requests.get(owner) {
            Ok((state, ticket, parent)) => {
                matches!(state, OperationState::Pending | OperationState::Running)
                    && ticket.task == native
                    && JobOwnerOps(&captured.owner).accepts(parent)
            }
            Err(_) => false,
        };
        if !accepted {
            commands.entity(native).try_despawn();
            continue;
        }
        let job = captured.input.clone();
        let lane = job.lane();
        let wake = wake.as_deref().map(|wake| wake.0.clone());
        match BlockingRuntimeOps(&runtime).try_spawn(lane, wake, move || job.run()) {
            Ok(task) => {
                commands.entity(native).insert((
                    OperationState::Running,
                    JobRunning::<J> {
                        task,
                        canceled: false,
                    },
                ));
                commands
                    .entity(owner)
                    .remove::<JobRequest<J>>()
                    .insert(OperationState::Running);
            }
            Err(SpawnError::Full) => {}
            Err(error) => {
                commands
                    .entity(owner)
                    .remove::<JobSubmitted<J>>()
                    .insert(JobResult::<J>(Err(error.to_string())));
                commands.entity(native).try_despawn();
                ready.write(JobReady::of(owner));
            }
        }
    }
}

fn collect<J: Job>(
    mut running: RunningJobs<J>,
    requests: RequestingJobs<J>,
    mut ready: MessageWriter<JobReady<J>>,
    mut commands: Commands,
) {
    for (native, mut running, captured, target) in &mut running {
        let accepted = match target {
            Some(target) => match requests.get(target.entity()) {
                Ok((state, ticket, parent)) => {
                    matches!(state, OperationState::Pending | OperationState::Running)
                        && ticket.task == native
                        && JobOwnerOps(&captured.owner).accepts(parent)
                }
                Err(_) => false,
            },
            None => false,
        };
        if !accepted || running.canceled {
            if !running.canceled {
                running.task.cancel();
                running.canceled = true;
            }
            if running.task.is_finished() {
                commands.entity(native).try_despawn();
            }
            continue;
        }
        if !running.task.is_finished() {
            continue;
        }
        let Some(result) = running.task.poll() else {
            continue;
        };
        let owner = target.unwrap().entity();
        let result = result.map_err(|panic| WorkerPanic(panic).message());
        commands
            .entity(owner)
            .remove::<JobSubmitted<J>>()
            .insert(JobResult::<J>(result));
        commands.entity(native).try_despawn();
        ready.write(JobReady::of(owner));
    }
}

fn cancel<J: Job>(
    jobs: OwnedJobs<J>,
    mut running: Query<&mut JobRunning<J>>,
    mut commands: Commands,
) {
    for (entity, owner, parent, state, submitted) in &jobs {
        let changed_owner = !JobOwnerOps(owner).accepts(parent);
        if !changed_owner && matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        if let Some(submitted) = submitted {
            match running.get_mut(submitted.task) {
                Ok(mut running) if !running.canceled => {
                    running.task.cancel();
                    running.canceled = true;
                }
                Ok(_) => {}
                Err(_) => {
                    commands.entity(submitted.task).try_despawn();
                }
            }
        }
        commands
            .entity(entity)
            .remove::<(JobSubmitted<J>, JobRequest<J>, JobResult<J>, JobOwner<J>)>();
        if changed_owner && matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).insert(OperationState::Canceled);
        }
    }
}

fn retire<J: Job>(
    removed: On<Remove<OperationTarget>>,
    mut running: Query<&mut JobRunning<J>>,
    captured: Query<(), With<CapturedJob<J>>>,
    mut commands: Commands,
) {
    let native = removed.event_target();
    match running.get_mut(native) {
        Ok(mut running) if !running.canceled => {
            running.task.cancel();
            running.canceled = true;
        }
        Ok(_) => {}
        Err(_) if captured.contains(native) => {
            commands.entity(native).try_despawn();
        }
        Err(_) => {}
    }
}

fn cleanup<J: Job>(jobs: CompletedJobs<J>, mut commands: Commands) {
    for (entity, state) in &jobs {
        if matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(JobRequest<J>, JobSubmitted<J>, JobResult<J>, JobOwner<J>)>();
    }
}

fn wake<J: Job>(
    ready: Query<Entity, Added<JobResult<J>>>,
    mut retired: RemovedComponents<CapturedJob<J>>,
    wake: Option<Res<JobWake>>,
) {
    let mut drained = false;
    for _ in retired.read() {
        drained = true;
    }
    if (!ready.is_empty() || drained)
        && let Some(wake) = wake
    {
        wake.0.wake_by_ref();
    }
}

struct WorkerPanic(Box<dyn Any + Send>);

impl WorkerPanic {
    fn message(&self) -> String {
        if let Some(message) = self.0.downcast_ref::<String>() {
            return message.clone();
        }
        if let Some(message) = self.0.downcast_ref::<&str>() {
            return message.to_string();
        }
        "blocking job panicked".to_string()
    }
}

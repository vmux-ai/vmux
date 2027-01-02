use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bevy_app::{App, AppExit, Last, PostUpdate};
use bevy_ecs::prelude::*;
use vmux_ecs::ShutdownSet;
use vmux_time::{
    BackoffPolicy, Clock, Deadline, DeadlinePlugin, DeadlineReached, DeadlineSet, Debounce,
    RetryBackoff, TimePlugin,
};

use crate::state::{Phase, State};

#[vmux_macro::phantom_default]
#[vmux_macro::plugin(
    requires(
        TimePlugin,
        DeadlinePlugin<(DebounceTag, S)>,
        DeadlinePlugin<(PeriodicTag, S)>,
        DeadlinePlugin<(RetryTag, S)>,
    ),
    messages(AppExit),
    configure,
)]
pub struct AutoSavePlugin<S: Send + Sync + 'static>(PhantomData<fn() -> S>);

impl<S: Send + Sync + 'static> AutoSavePlugin<S> {
    fn configure(&self, app: &mut App) {
        app.configure_sets(
            PostUpdate,
            (
                AutoSaveSet::Track,
                AutoSaveSet::Apply,
                AutoSaveSet::Dispatch,
            )
                .chain(),
        )
        .configure_sets(
            Last,
            (
                ShutdownSet::Request.before(AutoSaveSet::Flush),
                AutoSaveSet::Flush.before(DeadlineSet::Sync),
            ),
        )
        .add_observer(on_dirty::<S>)
        .add_observer(on_debounce::<S>)
        .add_observer(on_periodic::<S>)
        .add_observer(on_retry::<S>)
        .add_observer(on_result::<S>)
        .add_systems(PostUpdate, arm_dirty::<S>.in_set(AutoSaveSet::Apply))
        .add_systems(
            PostUpdate,
            dispatch::<S>
                .in_set(AutoSaveSet::Dispatch)
                .ambiguous_with(AutoSaveSet::Dispatch),
        )
        .add_systems(
            Last,
            flush_on_exit::<S>
                .in_set(AutoSaveSet::Flush)
                .ambiguous_with(AutoSaveSet::Flush),
        );
    }
}

#[vmux_macro::system_set]
pub enum AutoSaveSet {
    Track,
    Apply,
    Dispatch,
    Flush,
}

#[derive(Event, Debug)]
#[vmux_macro::phantom_default(clone, copy)]
pub struct Dirty<S: Send + Sync + 'static>(PhantomData<fn() -> S>);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct FilePath(pub PathBuf);

impl From<PathBuf> for FilePath {
    fn from(path: PathBuf) -> Self {
        Self(path)
    }
}

impl From<&Path> for FilePath {
    fn from(path: &Path) -> Self {
        Self(path.to_path_buf())
    }
}

impl From<&str> for FilePath {
    fn from(path: &str) -> Self {
        Self(PathBuf::from(path))
    }
}

impl AsRef<Path> for FilePath {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct AutoSavePolicy {
    pub debounce: Duration,
    pub periodic: Option<Duration>,
    pub retry: BackoffPolicy,
}

impl Default for AutoSavePolicy {
    fn default() -> Self {
        Self {
            debounce: Duration::from_millis(500),
            periodic: Some(Duration::from_secs(60)),
            retry: BackoffPolicy::from((Duration::from_secs(1), Duration::from_secs(60))),
        }
    }
}

impl AutoSavePolicy {
    pub const IMMEDIATE: Self = Self {
        debounce: Duration::ZERO,
        periodic: None,
        retry: BackoffPolicy {
            initial: Duration::from_secs(1),
            max: Duration::from_secs(60),
            max_attempts: None,
            jitter_bps: 0,
        },
    };
}

#[derive(Component, Debug)]
#[require(State, AutoSavePolicy)]
#[vmux_macro::phantom_default(clone, copy)]
pub struct AutoSave<S: Send + Sync + 'static>(PhantomData<fn() -> S>);

#[derive(Component, Clone, Copy, Debug, Default)]
pub struct AutoSavePaused;

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct WriteRequest<S: Send + Sync + 'static> {
    #[event_target]
    pub entity: Entity,
    pub path: PathBuf,
    pub revision: u64,
    pub flush: bool,
    marker: PhantomData<fn() -> S>,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct WriteOutcome<S: Send + Sync + 'static> {
    #[event_target]
    pub entity: Entity,
    pub revision: u64,
    pub result: Result<(), String>,
    marker: PhantomData<fn() -> S>,
}

impl<S: Send + Sync + 'static> From<(Entity, u64, Result<(), String>)> for WriteOutcome<S> {
    fn from((entity, revision, result): (Entity, u64, Result<(), String>)) -> Self {
        Self {
            entity,
            revision,
            result,
            marker: PhantomData,
        }
    }
}

struct DebounceTag;

struct PeriodicTag;

struct RetryTag;

#[derive(Component)]
struct SaveDue<S: Send + Sync + 'static>(PhantomData<fn() -> S>);

impl<S: Send + Sync + 'static> Default for SaveDue<S> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

#[derive(Component)]
struct ForcedSaveDue<S: Send + Sync + 'static>(PhantomData<fn() -> S>);

impl<S: Send + Sync + 'static> Default for ForcedSaveDue<S> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

fn on_dirty<S: Send + Sync + 'static>(
    _: On<Dirty<S>>,
    clock: Res<Clock>,
    mut stores: Query<
        (
            Entity,
            &mut State,
            &AutoSavePolicy,
            Has<AutoSavePaused>,
            Has<Deadline<(PeriodicTag, S)>>,
            Has<ForcedSaveDue<S>>,
            Option<&RetryBackoff<(RetryTag, S)>>,
        ),
        With<AutoSave<S>>,
    >,
    mut commands: Commands,
) {
    for (entity, mut state, policy, paused, has_periodic, has_forced_due, retry) in &mut stores {
        let revision = state
            .loaded
            .unwrap_or_default()
            .max(state.dirty.unwrap_or_default())
            .max(state.saving.unwrap_or_default());
        state.dirty = Some(revision.saturating_add(1));
        if has_forced_due {
            continue;
        }
        if let Some(retry) = retry {
            if retry.next_retry.is_some() {
                continue;
            }
            if retry
                .policy
                .max_attempts
                .is_some_and(|n| retry.attempts >= n)
            {
                commands
                    .entity(entity)
                    .remove::<RetryBackoff<(RetryTag, S)>>();
            }
        }
        if paused || state.phase != Phase::Ready || state.saving.is_some() {
            continue;
        }
        if policy.debounce.is_zero() {
            commands.entity(entity).insert(SaveDue::<S>::default());
            continue;
        }
        commands
            .entity(entity)
            .remove::<SaveDue<S>>()
            .insert(Debounce::<(DebounceTag, S)>::from((
                &*clock,
                policy.debounce,
            )));
        if let Some(interval) = policy.periodic
            && !has_periodic
        {
            commands
                .entity(entity)
                .insert(Deadline::<(PeriodicTag, S)>::from((&*clock, interval)));
        }
    }
}

fn on_debounce<S: Send + Sync + 'static>(
    reached: On<DeadlineReached<(DebounceTag, S)>>,
    stores: Query<(), With<AutoSave<S>>>,
    mut commands: Commands,
) {
    if stores.contains(reached.entity) {
        commands
            .entity(reached.entity)
            .insert(SaveDue::<S>::default());
    }
}

fn on_periodic<S: Send + Sync + 'static>(
    reached: On<DeadlineReached<(PeriodicTag, S)>>,
    stores: Query<(), With<AutoSave<S>>>,
    mut commands: Commands,
) {
    if stores.contains(reached.entity) {
        commands
            .entity(reached.entity)
            .insert((SaveDue::<S>::default(), ForcedSaveDue::<S>::default()));
    }
}

fn on_retry<S: Send + Sync + 'static>(
    reached: On<DeadlineReached<(RetryTag, S)>>,
    stores: Query<(), With<AutoSave<S>>>,
    mut commands: Commands,
) {
    if stores.contains(reached.entity) {
        commands
            .entity(reached.entity)
            .insert((SaveDue::<S>::default(), ForcedSaveDue::<S>::default()));
    }
}

fn arm_dirty<S: Send + Sync + 'static>(
    clock: Res<Clock>,
    stores: Query<
        (
            Entity,
            &State,
            &AutoSavePolicy,
            Has<Debounce<(DebounceTag, S)>>,
            Has<Deadline<(PeriodicTag, S)>>,
            Has<SaveDue<S>>,
            Option<&RetryBackoff<(RetryTag, S)>>,
        ),
        (With<AutoSave<S>>, Without<AutoSavePaused>),
    >,
    mut commands: Commands,
) {
    for (entity, state, policy, has_debounce, has_periodic, has_due, retry) in &stores {
        if state.dirty.is_none() {
            if has_periodic {
                commands
                    .entity(entity)
                    .remove::<Deadline<(PeriodicTag, S)>>();
            }
            continue;
        }
        if state.phase != Phase::Ready || state.saving.is_some() {
            continue;
        }
        if retry.is_some_and(|r| {
            r.next_retry.is_some() || r.policy.max_attempts.is_some_and(|n| r.attempts >= n)
        }) {
            continue;
        }
        if has_due || has_debounce {
            if let Some(interval) = policy.periodic
                && !has_periodic
            {
                commands
                    .entity(entity)
                    .insert(Deadline::<(PeriodicTag, S)>::from((&*clock, interval)));
            }
            continue;
        }
        if policy.debounce.is_zero() {
            commands.entity(entity).insert(SaveDue::<S>::default());
            continue;
        }
        commands
            .entity(entity)
            .remove::<SaveDue<S>>()
            .insert(Debounce::<(DebounceTag, S)>::from((
                &*clock,
                policy.debounce,
            )));
        if let Some(interval) = policy.periodic
            && !has_periodic
        {
            commands
                .entity(entity)
                .insert(Deadline::<(PeriodicTag, S)>::from((&*clock, interval)));
        }
    }
}

fn dispatch<S: Send + Sync + 'static>(
    mut stores: Query<
        (
            Entity,
            &mut State,
            &FilePath,
            Option<&RetryBackoff<(RetryTag, S)>>,
        ),
        (With<AutoSave<S>>, With<SaveDue<S>>, Without<AutoSavePaused>),
    >,
    mut commands: Commands,
) {
    for (entity, mut state, path, retry) in &mut stores {
        if state.dirty.is_none() {
            commands
                .entity(entity)
                .remove::<(SaveDue<S>, ForcedSaveDue<S>)>();
            continue;
        }
        if state.phase != Phase::Ready || state.saving.is_some() {
            continue;
        }
        if retry.is_some_and(|retry| retry.next_retry.is_some()) {
            commands
                .entity(entity)
                .remove::<(SaveDue<S>, ForcedSaveDue<S>)>();
            continue;
        }
        let Some(revision) = state.dirty.take() else {
            continue;
        };
        state.saving = Some(revision);
        commands.entity(entity).remove::<(
            SaveDue<S>,
            ForcedSaveDue<S>,
            Debounce<(DebounceTag, S)>,
            Deadline<(PeriodicTag, S)>,
        )>();
        commands.trigger(WriteRequest::<S> {
            entity,
            path: path.0.clone(),
            revision,
            flush: false,
            marker: PhantomData,
        });
    }
}

fn on_result<S: Send + Sync + 'static>(
    result: On<WriteOutcome<S>>,
    clock: Res<Clock>,
    wake: Option<Res<vmux_time::TimeWake>>,
    mut stores: Query<
        (
            &mut State,
            &AutoSavePolicy,
            Has<AutoSavePaused>,
            Option<&mut RetryBackoff<(RetryTag, S)>>,
        ),
        With<AutoSave<S>>,
    >,
    mut commands: Commands,
) {
    let entity = result.entity;
    let Ok((mut state, policy, paused, retry)) = stores.get_mut(entity) else {
        return;
    };
    if state.saving != Some(result.revision) {
        return;
    }
    match &result.result {
        Ok(()) => {
            state.loaded = Some(result.revision);
            state.saving = None;
            state.error = None;
            commands
                .entity(entity)
                .remove::<RetryBackoff<(RetryTag, S)>>();
            if state.dirty.is_some() && !paused && state.phase == Phase::Ready {
                if policy.debounce.is_zero() {
                    commands.entity(entity).insert(SaveDue::<S>::default());
                    if let Some(wake) = wake.as_deref() {
                        wake.0.wake_by_ref();
                    }
                } else {
                    commands
                        .entity(entity)
                        .remove::<(SaveDue<S>, ForcedSaveDue<S>)>()
                        .insert(Debounce::<(DebounceTag, S)>::from((
                            &*clock,
                            policy.debounce,
                        )));
                    if let Some(interval) = policy.periodic {
                        commands
                            .entity(entity)
                            .insert(Deadline::<(PeriodicTag, S)>::from((&*clock, interval)));
                    }
                }
            }
        }
        Err(error) => {
            state.saving = None;
            state.dirty = Some(state.dirty.unwrap_or_default().max(result.revision));
            state.error = Some(error.clone());
            commands.entity(entity).remove::<(
                SaveDue<S>,
                ForcedSaveDue<S>,
                Debounce<(DebounceTag, S)>,
                Deadline<(PeriodicTag, S)>,
            )>();
            if let Some(mut retry) = retry {
                *retry = RetryBackoff::from((*retry, &*clock));
            } else {
                let next = RetryBackoff::<(RetryTag, S)>::from((policy.retry, &*clock));
                commands.entity(entity).insert(next);
            }
        }
    }
}

fn flush_on_exit<S: Send + Sync + 'static>(
    mut exits: MessageReader<AppExit>,
    mut stores: Query<
        (Entity, &mut State, &FilePath),
        (With<AutoSave<S>>, Without<AutoSavePaused>),
    >,
    mut commands: Commands,
) {
    if exits.read().count() == 0 {
        return;
    }
    for (entity, mut state, path) in &mut stores {
        if state.phase != Phase::Ready {
            continue;
        }
        let Some(revision) = state.dirty.take().or(state.saving) else {
            continue;
        };
        state.saving = Some(revision);
        commands.entity(entity).remove::<(
            SaveDue<S>,
            ForcedSaveDue<S>,
            Debounce<(DebounceTag, S)>,
            Deadline<(PeriodicTag, S)>,
            RetryBackoff<(RetryTag, S)>,
        )>();
        commands.trigger(WriteRequest::<S> {
            entity,
            path: path.0.clone(),
            revision,
            flush: true,
            marker: PhantomData,
        });
    }
}

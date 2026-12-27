use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bevy_app::{App, AppExit, Last, PostUpdate};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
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
        .configure_sets(Last, AutoSaveSet::Flush.before(DeadlineSet::Sync))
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

impl<S: Send + Sync + 'static> Dirty<S> {
    pub fn new() -> Self {
        Self(PhantomData)
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct StorePath(pub PathBuf);

impl StorePath {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }
}

impl AsRef<Path> for StorePath {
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
            retry: BackoffPolicy::exponential(Duration::from_secs(1), Duration::from_secs(60)),
        }
    }
}

impl AutoSavePolicy {
    pub const fn new(debounce: Duration, periodic: Option<Duration>, retry: BackoffPolicy) -> Self {
        Self {
            debounce,
            periodic,
            retry,
        }
    }

    pub const fn immediate() -> Self {
        Self {
            debounce: Duration::ZERO,
            periodic: None,
            retry: BackoffPolicy::exponential(Duration::from_secs(1), Duration::from_secs(60)),
        }
    }

    pub const fn with_debounce(mut self, debounce: Duration) -> Self {
        self.debounce = debounce;
        self
    }

    pub const fn with_periodic(mut self, periodic: Option<Duration>) -> Self {
        self.periodic = periodic;
        self
    }

    pub const fn with_retry(mut self, retry: BackoffPolicy) -> Self {
        self.retry = retry;
        self
    }
}

#[derive(Component, Debug)]
#[require(State, AutoSavePolicy)]
#[vmux_macro::phantom_default(clone, copy)]
pub struct AutoSave<S: Send + Sync + 'static>(PhantomData<fn() -> S>);

impl<S: Send + Sync + 'static> AutoSave<S> {
    pub fn new() -> Self {
        Self(PhantomData)
    }
}

#[derive(Component, Clone, Copy, Debug, Default)]
pub struct AutoSavePaused;

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct StoreWriteRequest<S: Send + Sync + 'static> {
    #[event_target]
    pub entity: Entity,
    pub path: PathBuf,
    pub revision: u64,
    pub flush: bool,
    marker: PhantomData<fn() -> S>,
}

impl<S: Send + Sync + 'static> StoreWriteRequest<S> {
    pub fn new(entity: Entity, path: PathBuf, revision: u64, flush: bool) -> Self {
        Self {
            entity,
            path,
            revision,
            flush,
            marker: PhantomData,
        }
    }
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct StoreWriteResult<S: Send + Sync + 'static> {
    #[event_target]
    pub entity: Entity,
    pub revision: u64,
    pub result: Result<(), String>,
    marker: PhantomData<fn() -> S>,
}

impl<S: Send + Sync + 'static> StoreWriteResult<S> {
    pub fn new(entity: Entity, revision: u64, result: Result<(), String>) -> Self {
        Self {
            entity,
            revision,
            result,
            marker: PhantomData,
        }
    }

    pub fn ok(entity: Entity, revision: u64) -> Self {
        Self::new(entity, revision, Ok(()))
    }

    pub fn err(entity: Entity, revision: u64, error: impl Into<String>) -> Self {
        Self::new(entity, revision, Err(error.into()))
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

type DirtyStoreItem<'a, S> = (
    Entity,
    &'a mut State,
    &'a AutoSavePolicy,
    Has<AutoSavePaused>,
    Has<Deadline<(PeriodicTag, S)>>,
    Has<ForcedSaveDue<S>>,
    Option<&'a RetryBackoff<(RetryTag, S)>>,
);

type ArmStoreItem<'a, S> = (
    Entity,
    &'a State,
    &'a AutoSavePolicy,
    Has<Debounce<(DebounceTag, S)>>,
    Has<Deadline<(PeriodicTag, S)>>,
    Has<SaveDue<S>>,
    Option<&'a RetryBackoff<(RetryTag, S)>>,
);

type DispatchStoreItem<'a, S> = (
    Entity,
    &'a mut State,
    &'a StorePath,
    Option<&'a RetryBackoff<(RetryTag, S)>>,
);

type ResultStoreItem<'a, S> = (
    &'a mut State,
    &'a AutoSavePolicy,
    Has<AutoSavePaused>,
    Option<&'a mut RetryBackoff<(RetryTag, S)>>,
);

type ActiveAutoSave<S> = (With<AutoSave<S>>, Without<AutoSavePaused>);

type DueAutoSave<S> = (With<AutoSave<S>>, With<SaveDue<S>>, Without<AutoSavePaused>);

#[derive(SystemParam)]
struct DirtyStores<'w, 's, S: Send + Sync + 'static> {
    clock: Res<'w, Clock>,
    stores: Query<'w, 's, DirtyStoreItem<'static, S>, With<AutoSave<S>>>,
    commands: Commands<'w, 's>,
}

impl<S: Send + Sync + 'static> DirtyStores<'_, '_, S> {
    fn mark(&mut self) {
        for (entity, mut state, policy, paused, has_periodic, has_forced_due, retry) in
            &mut self.stores
        {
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
                if retry.policy.exhausted(retry.attempts) {
                    self.commands
                        .entity(entity)
                        .remove::<RetryBackoff<(RetryTag, S)>>();
                }
            }
            if paused || state.phase != Phase::Ready || state.saving.is_some() {
                continue;
            }
            if policy.debounce.is_zero() {
                self.commands.entity(entity).insert(SaveDue::<S>::default());
                continue;
            }
            self.commands.entity(entity).remove::<SaveDue<S>>().insert(
                Debounce::<(DebounceTag, S)>::after(&self.clock, policy.debounce),
            );
            if let Some(interval) = policy.periodic
                && !has_periodic
            {
                self.commands
                    .entity(entity)
                    .insert(Deadline::<(PeriodicTag, S)>::after(&self.clock, interval));
            }
        }
    }
}

fn on_dirty<S: Send + Sync + 'static>(_: On<Dirty<S>>, mut stores: DirtyStores<S>) {
    stores.mark();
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
    stores: Query<ArmStoreItem<'_, S>, ActiveAutoSave<S>>,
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
        if retry.is_some_and(|retry| {
            retry.next_retry.is_some() || retry.policy.exhausted(retry.attempts)
        }) {
            continue;
        }
        if has_due || has_debounce {
            if let Some(interval) = policy.periodic
                && !has_periodic
            {
                commands
                    .entity(entity)
                    .insert(Deadline::<(PeriodicTag, S)>::after(&clock, interval));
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
            .insert(Debounce::<(DebounceTag, S)>::after(&clock, policy.debounce));
        if let Some(interval) = policy.periodic
            && !has_periodic
        {
            commands
                .entity(entity)
                .insert(Deadline::<(PeriodicTag, S)>::after(&clock, interval));
        }
    }
}

fn dispatch<S: Send + Sync + 'static>(
    mut stores: Query<DispatchStoreItem<'_, S>, DueAutoSave<S>>,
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
        commands.trigger(StoreWriteRequest::<S>::new(
            entity,
            path.0.clone(),
            revision,
            false,
        ));
    }
}

fn on_result<S: Send + Sync + 'static>(
    result: On<StoreWriteResult<S>>,
    clock: Res<Clock>,
    wake: Option<Res<vmux_time::TimeWake>>,
    mut stores: Query<ResultStoreItem<'_, S>, With<AutoSave<S>>>,
    mut commands: Commands,
) {
    let entity = result.entity;
    let Ok((mut state, policy, paused, retry)) = stores.get_mut(entity) else {
        return;
    };
    match &result.result {
        Ok(()) => {
            if state.saving != Some(result.revision) {
                return;
            }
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
                        .insert(Debounce::<(DebounceTag, S)>::after(&clock, policy.debounce));
                    if let Some(interval) = policy.periodic {
                        commands
                            .entity(entity)
                            .insert(Deadline::<(PeriodicTag, S)>::after(&clock, interval));
                    }
                }
            }
        }
        Err(error) => {
            if state.saving != Some(result.revision) {
                return;
            }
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
                *retry = retry.with_failure(&clock);
            } else {
                commands
                    .entity(entity)
                    .insert(RetryBackoff::<(RetryTag, S)>::scheduled(
                        policy.retry,
                        &clock,
                    ));
            }
        }
    }
}

fn flush_on_exit<S: Send + Sync + 'static>(
    mut exits: MessageReader<AppExit>,
    mut stores: Query<(Entity, &mut State, &StorePath), ActiveAutoSave<S>>,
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
        commands.trigger(StoreWriteRequest::<S>::new(
            entity,
            path.0.clone(),
            revision,
            true,
        ));
    }
}

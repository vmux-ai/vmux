use std::marker::PhantomData;
use std::time::Duration;

use bevy_app::{App, First, Plugin, Update};
use bevy_ecs::prelude::{
    Commands, Component, Entity, EntityEvent, IntoScheduleConfigs, On, Query, Remove, Res,
    Resource, SystemSet,
};
use vmux_time::{Clock, Deadline, DeadlinePlugin, DeadlineSet, TimePlugin, TimeWake};

use crate::JobWake;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SearchSet;

pub struct SearchPlugin<M> {
    debounce: Duration,
    marker: PhantomData<fn() -> M>,
}

impl<M> SearchPlugin<M> {
    pub fn new(debounce: Duration) -> Self {
        Self {
            debounce,
            marker: PhantomData,
        }
    }
}

impl<M: Send + Sync + 'static> Plugin for SearchPlugin<M> {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<TimePlugin>() {
            app.add_plugins(TimePlugin);
        }
        app.add_plugins(DeadlinePlugin::<Pending<M>>::default())
            .insert_resource(Debounce::<M>(self.debounce, PhantomData))
            .add_observer(request::<M>)
            .add_observer(cancel::<M>)
            .add_observer(cleanup::<M>)
            .add_systems(First, sync_wake.before(DeadlineSet::Wake))
            .add_systems(Update, publish::<M>.in_set(SearchSet));
    }
}

#[derive(Component)]
pub struct State<M> {
    query: Option<String>,
    revision: u64,
    marker: PhantomData<fn() -> M>,
}

impl<M> Default for State<M> {
    fn default() -> Self {
        Self {
            query: None,
            revision: 0,
            marker: PhantomData,
        }
    }
}

pub struct StateOps<'a, M>(pub &'a State<M>);

impl<'a, M> StateOps<'a, M> {
    pub fn query(self) -> Option<&'a str> {
        self.0.query.as_deref()
    }

    pub fn matches(self, revision: u64) -> bool {
        revision != 0 && self.0.revision == revision
    }
}

struct StateMut<'a, M>(&'a mut State<M>);

impl<M> StateMut<'_, M> {
    fn request(self, query: &str, force: bool) -> Option<u64> {
        if !force && self.0.query.as_deref() == Some(query) {
            return None;
        }
        self.0.query = Some(query.to_string());
        self.0.revision = self.0.revision.wrapping_add(1).max(1);
        Some(self.0.revision)
    }

    fn cancel(self) {
        self.0.query = None;
        self.0.revision = self.0.revision.wrapping_add(1).max(1);
    }
}

#[derive(EntityEvent)]
pub struct Request<M: Send + Sync + 'static> {
    #[event_target]
    pub target: Entity,
    pub query: String,
    force: bool,
    marker: PhantomData<fn() -> M>,
}

impl<M: Send + Sync + 'static> Request<M> {
    pub fn new(target: Entity, query: String) -> Self {
        Self {
            target,
            query,
            force: false,
            marker: PhantomData,
        }
    }

    pub fn forced(target: Entity, query: String) -> Self {
        Self {
            target,
            query,
            force: true,
            marker: PhantomData,
        }
    }
}

#[derive(EntityEvent)]
pub struct Cancel<M: Send + Sync + 'static> {
    #[event_target]
    pub target: Entity,
    marker: PhantomData<fn() -> M>,
}

impl<M: Send + Sync + 'static> Cancel<M> {
    pub fn new(target: Entity) -> Self {
        Self {
            target,
            marker: PhantomData,
        }
    }
}

#[derive(EntityEvent)]
pub struct Ready<M: Send + Sync + 'static> {
    #[event_target]
    pub target: Entity,
    pub query: String,
    pub revision: u64,
    marker: PhantomData<fn() -> M>,
}

#[derive(Resource)]
struct Debounce<M>(Duration, PhantomData<fn() -> M>);

#[derive(Component)]
struct Pending<M> {
    query: String,
    revision: u64,
    marker: PhantomData<fn() -> M>,
}

fn sync_wake(
    job_wake: Option<Res<JobWake>>,
    time_wake: Option<Res<TimeWake>>,
    mut commands: Commands,
) {
    if time_wake.is_none()
        && let Some(job_wake) = job_wake
    {
        commands.insert_resource(TimeWake(job_wake.0.clone()));
    }
}

fn request<M: Send + Sync + 'static>(
    trigger: On<Request<M>>,
    clock: Res<Clock>,
    debounce: Res<Debounce<M>>,
    mut states: Query<&mut State<M>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let Ok(mut state) = states.get_mut(event.target) else {
        return;
    };
    let Some(revision) = StateMut(&mut state).request(&event.query, event.force) else {
        return;
    };
    if debounce.0.is_zero() {
        commands
            .entity(event.target)
            .try_remove::<(Pending<M>, Deadline<Pending<M>>)>();
        commands.trigger(Ready::<M> {
            target: event.target,
            query: event.query.clone(),
            revision,
            marker: PhantomData,
        });
        return;
    }
    commands.entity(event.target).insert((
        Pending::<M> {
            query: event.query.clone(),
            revision,
            marker: PhantomData,
        },
        Deadline::<Pending<M>>::after(&clock, debounce.0),
    ));
}

fn cancel<M: Send + Sync + 'static>(
    trigger: On<Cancel<M>>,
    mut states: Query<&mut State<M>>,
    mut commands: Commands,
) {
    let target = trigger.event().target;
    if let Ok(mut state) = states.get_mut(target) {
        StateMut(&mut state).cancel();
    }
    commands
        .entity(target)
        .try_remove::<(Pending<M>, Deadline<Pending<M>>)>();
}

fn cleanup<M: Send + Sync + 'static>(trigger: On<Remove<State<M>>>, mut commands: Commands) {
    commands
        .entity(trigger.event_target())
        .try_remove::<(Pending<M>, Deadline<Pending<M>>)>();
}

type PendingSearches<'w, 's, M> = Query<
    'w,
    's,
    (
        Entity,
        &'static State<M>,
        &'static Pending<M>,
        Option<&'static Deadline<Pending<M>>>,
    ),
>;

fn publish<M: Send + Sync + 'static>(
    clock: Res<Clock>,
    pending: PendingSearches<'_, '_, M>,
    mut commands: Commands,
) {
    for (target, state, pending, deadline) in &pending {
        if deadline.is_some_and(|deadline| !vmux_time::DeadlineOps(deadline).is_due(&clock)) {
            continue;
        }
        let ready = StateOps(state).matches(pending.revision)
            && StateOps(state).query() == Some(pending.query.as_str());
        let query = pending.query.clone();
        let revision = pending.revision;
        commands
            .entity(target)
            .try_remove::<(Pending<M>, Deadline<Pending<M>>)>();
        if ready {
            commands.trigger(Ready::<M> {
                target,
                query,
                revision,
                marker: PhantomData,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use std::task::{Wake, Waker};

    use bevy_ecs::prelude::Single;

    use super::*;

    struct Catalog;

    struct CounterWake(AtomicUsize);

    impl Wake for CounterWake {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[derive(Component, Default)]
    struct Captured(Vec<(String, u64)>);

    fn capture(trigger: On<Ready<Catalog>>, mut captured: Single<&mut Captured>) {
        captured
            .0
            .push((trigger.event().query.clone(), trigger.event().revision));
    }

    #[test]
    fn latest_request_replaces_pending_work() {
        let mut app = App::new();
        app.add_plugins(SearchPlugin::<Catalog>::new(Duration::from_secs(1)))
            .add_observer(capture);
        let target = app
            .world_mut()
            .spawn((State::<Catalog>::default(), Captured::default()))
            .id();

        app.world_mut()
            .trigger(Request::<Catalog>::new(target, "old".to_string()));
        app.world_mut()
            .trigger(Request::<Catalog>::new(target, "latest".to_string()));
        app.update();

        let pending = app.world().get::<Pending<Catalog>>(target).unwrap();
        let state = app.world().get::<State<Catalog>>(target).unwrap();
        let captured = app.world().get::<Captured>(target).unwrap();
        assert_eq!(pending.query, "latest");
        assert!(StateOps(state).matches(pending.revision));
        assert!(captured.0.is_empty());
    }

    #[test]
    fn duplicate_requests_are_suppressed() {
        let mut app = App::new();
        app.add_plugins(SearchPlugin::<Catalog>::new(Duration::ZERO))
            .add_observer(capture);
        let target = app
            .world_mut()
            .spawn((State::<Catalog>::default(), Captured::default()))
            .id();

        app.world_mut()
            .trigger(Request::<Catalog>::new(target, "same".to_string()));
        app.world_mut()
            .trigger(Request::<Catalog>::new(target, "same".to_string()));
        app.update();

        assert_eq!(app.world().get::<Captured>(target).unwrap().0.len(), 1);
    }

    #[test]
    fn cancel_invalidates_pending_results() {
        let mut app = App::new();
        app.add_plugins(SearchPlugin::<Catalog>::new(Duration::from_secs(1)))
            .add_observer(capture);
        let target = app
            .world_mut()
            .spawn((State::<Catalog>::default(), Captured::default()))
            .id();

        app.world_mut()
            .trigger(Request::<Catalog>::new(target, "query".to_string()));
        app.world_mut().trigger(Cancel::<Catalog>::new(target));
        app.update();

        assert!(app.world().get::<Captured>(target).unwrap().0.is_empty());
    }

    #[test]
    fn pending_debounce_does_not_busy_spin_and_wakes_when_due() {
        let counter = Arc::new(CounterWake(AtomicUsize::new(0)));
        let mut app = App::new();
        app.insert_resource(JobWake(Waker::from(counter.clone())))
            .add_plugins(SearchPlugin::<Catalog>::new(Duration::from_millis(30)))
            .add_observer(capture);
        let target = app
            .world_mut()
            .spawn((State::<Catalog>::default(), Captured::default()))
            .id();

        app.update();
        assert_eq!(counter.0.load(Ordering::Relaxed), 0);

        app.world_mut()
            .trigger(Request::<Catalog>::new(target, "query".to_string()));
        app.update();
        app.update();
        assert_eq!(counter.0.load(Ordering::Relaxed), 0);

        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while counter.0.load(Ordering::Relaxed) == 0 {
            assert!(std::time::Instant::now() < deadline, "timer did not wake");
            std::thread::sleep(Duration::from_millis(5));
        }
        app.update();
        assert_eq!(
            app.world().get::<Captured>(target).unwrap().0,
            vec![("query".to_string(), 1)]
        );
    }
}

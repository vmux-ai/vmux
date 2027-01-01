use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::mem;
use std::rc::Rc;

use bevy_app::{App, Plugin as BevyPlugin, PluginsState};
use bevy_ecs::component::Component;
use bevy_ecs::message::{Message, PopulatedMessageReader};
use bevy_ecs::name::Name;
use bevy_ecs::schedule::ScheduleLabel;
use bevy_ecs::system::{If, Single};
#[cfg(test)]
use bevy_ecs::world::World;
use bevy_window::AppLifecycle;
use vmux_api::page::UiStateEmit;
use vmux_ui::hooks::transport::BytesListener;

#[cfg(test)]
use crate::client::actions::MountRetired;

pub struct RuntimePlugin;

impl BevyPlugin for RuntimePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<AppLifecycle>()
            .add_message::<UiStateEmit>()
            .init_schedule(CollectUiStateEmits)
            .add_systems(CollectUiStateEmits, collect_ui_state);
        let world = app.world_mut();
        if world
            .query::<&PendingUiEmits>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((Name::new("Pending UI emits"), PendingUiEmits::default()));
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct MountId(pub u64);

impl From<&RuntimeHandle> for MountId {
    fn from(runtime: &RuntimeHandle) -> Self {
        let next = runtime.0.next_mount.get().wrapping_add(1).max(1);
        runtime.0.next_mount.set(next);
        let mount = Self(next);
        runtime.0.listeners.borrow_mut().live_mounts.insert(mount);
        mount
    }
}

#[derive(Clone)]
pub struct RuntimeHandle(pub(super) Rc<RuntimeInner>);

pub(super) struct RuntimeInner {
    state: RefCell<MobileRuntime>,
    pub(super) listeners: RefCell<ListenerRegistry>,
    deferred: RefCell<Vec<Box<dyn FnOnce(&mut MobileRuntime)>>>,
    next_mount: Cell<u64>,
}

impl From<&RuntimeInner> for () {
    fn from(inner: &RuntimeInner) {
        let emits = {
            let Ok(mut runtime) = inner.state.try_borrow_mut() else {
                tracing::error!("runtime: re-entered while ECS was running; turn dropped");
                return;
            };
            if runtime.finished {
                return;
            }
            for action in mem::take(&mut *inner.deferred.borrow_mut()) {
                action(&mut runtime);
            }
            if !matches!(
                runtime.lifecycle,
                AppLifecycle::Running | AppLifecycle::WillSuspend | AppLifecycle::WillResume
            ) {
                return;
            }
            let turn_lifecycle = runtime.lifecycle;
            let turn_generation = runtime.lifecycle_generation;
            runtime.app.update();
            for action in mem::take(&mut *inner.deferred.borrow_mut()) {
                action(&mut runtime);
            }
            runtime.app.world_mut().run_schedule(CollectUiStateEmits);
            let drained = {
                let world = runtime.app.world_mut();
                world
                    .query::<&mut PendingUiEmits>()
                    .single_mut(world)
                    .map(|mut pending| mem::take(&mut pending.0))
                    .unwrap_or_default()
            };
            if turn_lifecycle == AppLifecycle::WillSuspend
                && runtime.lifecycle_generation == turn_generation
                && runtime.lifecycle == AppLifecycle::WillSuspend
            {
                runtime.lifecycle = AppLifecycle::Suspended;
            }
            if runtime.app.should_exit().is_some() {
                runtime.finished = true;
            }
            drained
        };
        for emit in emits {
            let listeners = inner
                .listeners
                .borrow_mut()
                .slots
                .remove(&emit.id)
                .unwrap_or_default();
            if listeners.is_empty() {
                tracing::debug!(id = emit.id, "UI state emit had no listener");
                continue;
            }
            let mut surviving = Vec::with_capacity(listeners.len());
            for (mount, mut listener) in listeners {
                if !inner.listeners.borrow().live_mounts.contains(&mount) {
                    continue;
                }
                if listener(&emit.bytes) {
                    surviving.push((mount, listener));
                }
            }
            if surviving.is_empty() {
                continue;
            }
            let registry = &mut *inner.listeners.borrow_mut();
            let entries = registry.slots.entry(emit.id).or_default();
            for (mount, listener) in surviving {
                if !registry.live_mounts.contains(&mount)
                    || entries.iter().any(|(existing, _)| *existing == mount)
                {
                    continue;
                }
                entries.push((mount, listener));
            }
        }
    }
}

struct MobileRuntime {
    app: App,
    lifecycle: AppLifecycle,
    lifecycle_generation: u64,
    finished: bool,
}

#[derive(Default)]
pub(super) struct ListenerRegistry {
    pub(super) live_mounts: HashSet<MountId>,
    pub(super) slots: HashMap<String, Vec<(MountId, BytesListener)>>,
}

#[derive(Component, Default)]
struct PendingUiEmits(Vec<UiStateEmit>);

#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
struct CollectUiStateEmits;

fn collect_ui_state(
    mut emitted: PopulatedMessageReader<UiStateEmit>,
    If(mut pending): If<Single<&mut PendingUiEmits>>,
) {
    for emit in emitted.read() {
        pending.0.push(UiStateEmit {
            id: emit.id.clone(),
            bytes: emit.bytes.clone(),
        });
    }
}

impl From<App> for RuntimeHandle {
    fn from(mut app: App) -> Self {
        while app.plugins_state() == PluginsState::Adding {
            bevy_tasks::tick_global_task_pools_on_main_thread();
        }
        app.finish();
        app.cleanup();
        Self(Rc::new(RuntimeInner {
            state: RefCell::new(MobileRuntime {
                app,
                lifecycle: AppLifecycle::Idle,
                lifecycle_generation: 0,
                finished: false,
            }),
            listeners: RefCell::new(ListenerRegistry::default()),
            deferred: RefCell::new(Vec::new()),
            next_mount: Cell::new(0),
        }))
    }
}

impl<M: Message> From<(&RuntimeHandle, M)> for RuntimeHandle {
    fn from((runtime, message): (&RuntimeHandle, M)) -> Self {
        if let Ok(mut state) = runtime.0.state.try_borrow_mut() {
            state.app.world_mut().write_message(message);
            return runtime.clone();
        }
        runtime.0.deferred.borrow_mut().push(Box::new(move |state| {
            state.app.world_mut().write_message(message);
        }));
        runtime.clone()
    }
}

impl From<(AppLifecycle, &RuntimeHandle)> for RuntimeHandle {
    fn from((lifecycle, runtime): (AppLifecycle, &RuntimeHandle)) -> Self {
        if let Ok(mut state) = runtime.0.state.try_borrow_mut() {
            state.lifecycle = lifecycle;
            state.lifecycle_generation = state.lifecycle_generation.wrapping_add(1);
            state.app.world_mut().write_message(lifecycle);
            return runtime.clone();
        }
        runtime.0.deferred.borrow_mut().push(Box::new(move |state| {
            state.lifecycle = lifecycle;
            state.lifecycle_generation = state.lifecycle_generation.wrapping_add(1);
            state.app.world_mut().write_message(lifecycle);
        }));
        runtime.clone()
    }
}

impl From<&RuntimeHandle> for () {
    fn from(runtime: &RuntimeHandle) {
        let () = (&*runtime.0).into();
    }
}

#[cfg(test)]
impl RuntimeHandle {
    pub(crate) fn send<M: Message>(&self, message: M) {
        let _ = Self::from((self, message));
    }

    pub(crate) fn report_lifecycle(&self, lifecycle: AppLifecycle) {
        let _ = Self::from((lifecycle, self));
    }

    pub(crate) fn update(&self) {
        let () = self.into();
    }

    pub(crate) fn allocate_mount(&self) -> MountId {
        MountId::from(self)
    }

    fn listen<M: Message>(&self, mount: MountId, id: &str, listener: BytesListener, refresh: M) {
        {
            let mut registry = self.0.listeners.borrow_mut();
            registry.live_mounts.insert(mount);
            let entries = registry.slots.entry(id.to_string()).or_default();
            if let Some((_, existing_listener)) = entries
                .iter_mut()
                .find(|(existing_mount, _)| *existing_mount == mount)
            {
                *existing_listener = listener;
            } else {
                entries.push((mount, listener));
            }
        }
        self.send(refresh);
    }

    fn unmount(&self, mount: MountId) {
        {
            let mut registry = self.0.listeners.borrow_mut();
            registry.live_mounts.remove(&mount);
            registry.slots.retain(|_, entries| {
                entries.retain(|(entry_mount, _)| *entry_mount != mount);
                !entries.is_empty()
            });
        }
        self.send(MountRetired(mount));
    }

    pub(crate) fn with_world<R>(&self, read: impl FnOnce(&World) -> R) -> R {
        let runtime = self.0.state.borrow();
        read(runtime.app.world())
    }

    pub(crate) fn with_world_mut<R>(&self, mutate: impl FnOnce(&mut World) -> R) -> R {
        let mut runtime = self.0.state.borrow_mut();
        mutate(runtime.app.world_mut())
    }

    pub(crate) fn listener_count(&self, id: &str) -> usize {
        self.0.listeners.borrow().slots.get(id).map_or(0, Vec::len)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use bevy_app::{AppExit, Update};
    use bevy_ecs::message::MessageReader;
    use bevy_ecs::resource::Resource;
    use bevy_ecs::system::{NonSend, ResMut};

    #[derive(Resource, Default)]
    struct Turns(usize);

    #[derive(Message)]
    struct Ping;

    #[derive(Resource, Default)]
    struct Pings(usize);

    struct CountingFixture;

    impl CountingFixture {
        fn build() -> RuntimeHandle {
            let mut app = App::new();
            app.add_plugins(RuntimePlugin)
                .add_message::<Ping>()
                .add_message::<MountRetired>()
                .init_resource::<Turns>()
                .init_resource::<Pings>()
                .add_systems(
                    Update,
                    (
                        |mut turns: ResMut<Turns>| turns.0 += 1,
                        |mut reader: MessageReader<Ping>, mut pings: ResMut<Pings>| {
                            pings.0 += reader.read().count();
                        },
                    ),
                );
            RuntimeHandle::from(app)
        }

        fn turns(runtime: &RuntimeHandle) -> usize {
            runtime.with_world(|world| world.resource::<Turns>().0)
        }
    }

    #[test]
    fn an_idle_world_does_not_run_until_it_is_told_the_app_is_running() {
        let runtime = CountingFixture::build();
        runtime.update();
        assert_eq!(
            CountingFixture::turns(&runtime),
            0,
            "a world nobody has resumed must not run"
        );

        runtime.report_lifecycle(AppLifecycle::Running);
        runtime.update();
        assert_eq!(CountingFixture::turns(&runtime), 1);
    }

    #[test]
    fn suspending_owes_exactly_one_more_turn_and_then_stops() {
        let runtime = CountingFixture::build();
        runtime.report_lifecycle(AppLifecycle::Running);
        runtime.update();

        runtime.report_lifecycle(AppLifecycle::WillSuspend);
        runtime.update();
        let owed = CountingFixture::turns(&runtime);
        assert_eq!(owed, 2, "WillSuspend is owed the frame a plugin saves from");

        for _ in 0..5 {
            runtime.update();
        }
        assert_eq!(
            owed,
            CountingFixture::turns(&runtime),
            "a suspended world must not run"
        );
    }

    #[test]
    fn a_resumed_world_runs_again() {
        let runtime = CountingFixture::build();
        runtime.report_lifecycle(AppLifecycle::Running);
        runtime.report_lifecycle(AppLifecycle::WillSuspend);
        runtime.update();
        runtime.update();
        let suspended = CountingFixture::turns(&runtime);

        runtime.report_lifecycle(AppLifecycle::Running);
        runtime.update();
        assert_eq!(CountingFixture::turns(&runtime), suspended + 1);
    }

    #[test]
    fn a_world_that_has_exited_stops_running_systems() {
        let runtime = CountingFixture::build();
        runtime.report_lifecycle(AppLifecycle::Running);
        runtime.update();
        runtime.send(AppExit::Success);
        runtime.update();
        let exited = CountingFixture::turns(&runtime);

        runtime.update();
        assert_eq!(
            exited,
            CountingFixture::turns(&runtime),
            "an exited world must not run again"
        );
    }

    #[test]
    fn callbacks_deliver_after_releasing_runtime_borrow_and_preserve_independent_mounts() {
        let runtime = CountingFixture::build();
        runtime.report_lifecycle(AppLifecycle::Running);

        let mount_a = MountId::from(&runtime);
        let mount_b = MountId::from(&runtime);
        let hits_a = Rc::new(Cell::new(0usize));
        let hits_b = Rc::new(Cell::new(0usize));

        let cb_runtime = runtime.clone();
        let cb_hits_a = hits_a.clone();
        runtime.listen(
            mount_a,
            "state.demo",
            Box::new(move |_| {
                cb_hits_a.set(cb_hits_a.get() + 1);
                cb_runtime.send(Ping);
                true
            }),
            Ping,
        );
        let cb_hits_b = hits_b.clone();
        runtime.listen(
            mount_b,
            "state.demo",
            Box::new(move |_| {
                cb_hits_b.set(cb_hits_b.get() + 1);
                true
            }),
            Ping,
        );
        assert_eq!(runtime.listener_count("state.demo"), 2);

        runtime.send(UiStateEmit {
            id: "state.demo".to_string(),
            bytes: vec![1],
        });
        runtime.update();
        assert_eq!(hits_a.get(), 1);
        assert_eq!(hits_b.get(), 1);

        runtime.unmount(mount_a);
        assert_eq!(runtime.listener_count("state.demo"), 1);

        runtime.send(UiStateEmit {
            id: "state.demo".to_string(),
            bytes: vec![2],
        });
        runtime.update();
        assert_eq!(hits_a.get(), 1);
        assert_eq!(hits_b.get(), 2);
        assert_eq!(runtime.with_world(|world| world.resource::<Pings>().0), 3);
    }

    struct TestHandleSlot(Rc<RefCell<Option<RuntimeHandle>>>);

    #[test]
    fn reentrant_running_during_will_suspend_does_not_freeze() {
        let handle_slot: Rc<RefCell<Option<RuntimeHandle>>> = Rc::new(RefCell::new(None));
        let mut app = App::new();
        app.add_plugins(RuntimePlugin)
            .add_message::<MountRetired>()
            .init_resource::<Turns>()
            .insert_non_send(TestHandleSlot(handle_slot.clone()))
            .add_systems(
                Update,
                |mut turns: ResMut<Turns>, slot: NonSend<TestHandleSlot>| {
                    turns.0 += 1;
                    if turns.0 == 2
                        && let Some(runtime) = slot.0.borrow().clone()
                    {
                        runtime.report_lifecycle(AppLifecycle::Running);
                    }
                },
            );
        let runtime = RuntimeHandle::from(app);
        *handle_slot.borrow_mut() = Some(runtime.clone());
        runtime.report_lifecycle(AppLifecycle::Running);
        runtime.update();
        assert_eq!(CountingFixture::turns(&runtime), 1);

        runtime.report_lifecycle(AppLifecycle::WillSuspend);
        runtime.update();
        assert_eq!(CountingFixture::turns(&runtime), 2);

        runtime.update();
        assert_eq!(CountingFixture::turns(&runtime), 3);
        *handle_slot.borrow_mut() = None;
    }

    #[test]
    fn reentrant_will_suspend_during_running_grants_owed_turn_then_suspends() {
        let handle_slot: Rc<RefCell<Option<RuntimeHandle>>> = Rc::new(RefCell::new(None));
        let mut app = App::new();
        app.add_plugins(RuntimePlugin)
            .add_message::<MountRetired>()
            .init_resource::<Turns>()
            .insert_non_send(TestHandleSlot(handle_slot.clone()))
            .add_systems(
                Update,
                |mut turns: ResMut<Turns>, slot: NonSend<TestHandleSlot>| {
                    turns.0 += 1;
                    if turns.0 == 1
                        && let Some(runtime) = slot.0.borrow().clone()
                    {
                        runtime.report_lifecycle(AppLifecycle::WillSuspend);
                    }
                },
            );
        let runtime = RuntimeHandle::from(app);
        *handle_slot.borrow_mut() = Some(runtime.clone());
        runtime.report_lifecycle(AppLifecycle::Running);
        runtime.update();
        assert_eq!(CountingFixture::turns(&runtime), 1);

        runtime.update();
        assert_eq!(CountingFixture::turns(&runtime), 2);

        runtime.update();
        assert_eq!(CountingFixture::turns(&runtime), 2);
        *handle_slot.borrow_mut() = None;
    }
}

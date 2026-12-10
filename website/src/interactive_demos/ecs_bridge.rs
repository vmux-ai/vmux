use std::cell::RefCell;
use std::marker::PhantomData;
use std::rc::Rc;

use bevy_ecs::message::{Message, Messages};
use bevy_ecs::prelude::*;
use dioxus::prelude::*;

struct EcsInner<S> {
    world: World,
    schedule: Schedule,
    project: fn(&mut World) -> S,
}

pub struct EcsHost<S: Clone + 'static, E: Message + 'static> {
    inner: Rc<RefCell<EcsInner<S>>>,
    snapshot: Signal<S>,
    ticks: Signal<u64>,
    marker: PhantomData<fn(E)>,
}

impl<S: Clone + 'static, E: Message + 'static> Clone for EcsHost<S, E> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            snapshot: self.snapshot,
            ticks: self.ticks,
            marker: PhantomData,
        }
    }
}

impl<S: Clone + 'static, E: Message + 'static> EcsHost<S, E> {
    pub fn state(&self) -> S {
        (self.snapshot)()
    }

    pub fn ticks(&self) -> u64 {
        (self.ticks)()
    }

    pub fn send(&self, event: E) {
        let next = {
            let mut inner = self.inner.borrow_mut();
            inner.world.write_message(event);
            let EcsInner {
                world,
                schedule,
                project,
            } = &mut *inner;
            schedule.run(world);
            if let Some(mut messages) = world.get_resource_mut::<Messages<E>>() {
                messages.update();
            }
            project(world)
        };
        let mut snapshot = self.snapshot;
        let mut ticks = self.ticks;
        snapshot.set(next);
        ticks.set(ticks() + 1);
    }
}

pub fn use_ecs_host<S: Clone + 'static, E: Message + 'static>(
    init: impl FnOnce(&mut World, &mut Schedule),
    project: fn(&mut World) -> S,
) -> EcsHost<S, E> {
    let inner = use_hook(move || {
        let mut world = World::new();
        world.insert_resource(Messages::<E>::default());
        let mut schedule = Schedule::default();
        init(&mut world, &mut schedule);
        Rc::new(RefCell::new(EcsInner {
            world,
            schedule,
            project,
        }))
    });
    let initial = {
        let mut guard = inner.borrow_mut();
        let EcsInner { world, project, .. } = &mut *guard;
        project(world)
    };
    let snapshot = use_signal(move || initial);
    let ticks = use_signal(|| 0u64);
    EcsHost {
        inner,
        snapshot,
        ticks,
        marker: PhantomData,
    }
}

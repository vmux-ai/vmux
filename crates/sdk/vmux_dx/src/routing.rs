use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::{QueryData, QueryFilter};
use vmux_ecs::cli::{CliInvocation, CliOutcome};
use vmux_ecs::{CreatedAt, OperationState};

use crate::debug;
use crate::storage::Storage;
use crate::tui;
use crate::workspace;
use crate::{Accepted, Attempt, ExecuteStep, Predecessor, Step, Tail};

mod desktop_plan;
mod operations;
mod targets;
mod workflows;

pub(crate) struct RoutingPlugin;

impl bevy_app::Plugin for RoutingPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            targets::TargetsPlugin,
            workflows::WorkflowsPlugin,
            operations::OperationsPlugin,
        ))
        .configure_sets(
            Update,
            (
                RouteStep::Targets,
                RouteStep::Workflows,
                RouteStep::Operations,
            )
                .chain()
                .in_set(ExecuteStep::Plan),
        );
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum RouteStep {
    Targets,
    Workflows,
    Operations,
}

pub(super) struct PushStep<B: Bundle> {
    pub(super) owner: Entity,
    pub(super) bundle: B,
}

impl<B: Bundle> Command for PushStep<B> {
    type Out = ();

    fn apply(self, world: &mut World) {
        let previous = world.get::<Tail>(self.owner).and_then(|tail| tail.0);
        let mut step = world.spawn((
            Step,
            OperationState::Pending,
            CreatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(self.owner),
            Attempt(1),
            self.bundle,
        ));
        if let Some(previous) = previous {
            step.insert(Predecessor(previous));
        }
        let entity = step.id();
        if let Some(mut tail) = world.get_mut::<Tail>(self.owner) {
            tail.0 = Some(entity);
        }
    }
}

impl<W: Component> From<(Entity, &'static str, W)> for PushStep<(Name, W)> {
    fn from((owner, name, work): (Entity, &'static str, W)) -> Self {
        Self {
            owner,
            bundle: (Name::new(name), work),
        }
    }
}

pub(super) struct PushPassthroughStep<W: Component> {
    pub(super) owner: Entity,
    pub(super) name: &'static str,
    pub(super) work: W,
}

impl<W: Component> Command for PushPassthroughStep<W> {
    type Out = ();

    fn apply(self, world: &mut World) {
        PushStep {
            owner: self.owner,
            bundle: (Name::new(self.name), tui::PassthroughStep, self.work),
        }
        .apply(world);
    }
}

pub(super) struct PushRequest<T: Component + Clone> {
    pub(super) owner: Entity,
    pub(super) name: &'static str,
    pub(super) passthrough: bool,
    pub(super) request: T,
}

impl<T: Component + Clone> From<(Entity, &'static str, T)> for PushRequest<T> {
    fn from((owner, name, request): (Entity, &'static str, T)) -> Self {
        Self {
            owner,
            name,
            passthrough: false,
            request,
        }
    }
}

impl<T: Component + Clone> Command for PushRequest<T> {
    type Out = ();

    fn apply(self, world: &mut World) {
        let previous = world.get::<Tail>(self.owner).and_then(|tail| tail.0);
        let mut step = world.spawn((
            Step,
            OperationState::Pending,
            CreatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(self.owner),
            Attempt(1),
            Name::new(self.name),
        ));
        if self.passthrough {
            step.insert(tui::PassthroughStep);
        }
        if let Some(previous) = previous {
            step.insert(Predecessor(previous));
        }
        let entity = step.id();
        if let Some(mut tail) = world.get_mut::<Tail>(self.owner) {
            tail.0 = Some(entity);
        }
        world.trigger(debug::Requested {
            entity,
            request: self.request,
        });
    }
}

#[derive(Component)]
pub(crate) struct Planned;

#[derive(Component)]
pub(crate) struct AutoBuild;

#[derive(QueryData)]
pub(super) struct PlanRow {
    pub(super) entity: Entity,
    pub(super) invocation: &'static CliInvocation,
    pub(super) dispatch: Option<&'static workspace::Dispatch>,
    pub(super) storage: &'static Storage,
    pub(super) auto_build: Has<AutoBuild>,
    pub(super) tail: &'static Tail,
}

#[derive(QueryFilter)]
pub(super) struct PlanFilter {
    _accepted: With<Accepted>,
    _unplanned: Without<Planned>,
    _no_outcome: Without<CliOutcome>,
}

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::cli::{CliInvocation, CliResult};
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

#[derive(SystemParam)]
pub(super) struct Plans<'w, 's> {
    pub(super) commands: Commands<'w, 's>,
}

impl Plans<'_, '_> {
    pub(super) fn push<B: Bundle>(&mut self, owner: Entity, tail: &mut Tail, bundle: B) -> Entity {
        let mut step = self.commands.spawn((
            Step,
            OperationState::Pending,
            CreatedAt::now(),
            ChildOf(owner),
            Attempt(1),
            bundle,
        ));
        if let Some(previous) = tail.0 {
            step.insert(Predecessor(previous));
        }
        let entity = step.id();
        tail.0 = Some(entity);
        entity
    }

    pub(super) fn step<W: Component>(
        &mut self,
        owner: Entity,
        tail: &mut Tail,
        name: &'static str,
        work: W,
    ) {
        self.push(owner, tail, (Name::new(name), work));
    }

    pub(super) fn passthrough_step<W: Component>(
        &mut self,
        owner: Entity,
        tail: &mut Tail,
        name: &'static str,
        work: W,
    ) {
        self.push(owner, tail, (Name::new(name), tui::PassthroughStep, work));
    }

    pub(super) fn request<T: Component + Clone>(
        &mut self,
        owner: Entity,
        tail: &mut Tail,
        name: &'static str,
        request: T,
    ) {
        let entity = self.push(owner, tail, Name::new(name));
        self.commands.trigger(debug::Requested { entity, request });
    }

    pub(super) fn passthrough_request<T: Component + Clone>(
        &mut self,
        owner: Entity,
        tail: &mut Tail,
        name: &'static str,
        request: T,
    ) {
        let entity = self.push(owner, tail, (Name::new(name), tui::PassthroughStep));
        self.commands.trigger(debug::Requested { entity, request });
    }
}

#[derive(Component)]
pub(crate) struct Planned;

#[derive(Component)]
pub(crate) struct AutoBuild;

pub(super) type Planning<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static CliInvocation,
        Option<&'static workspace::Dispatch>,
        &'static Storage,
        Has<AutoBuild>,
        &'static mut Tail,
    ),
    (With<Accepted>, Without<Planned>, Without<CliResult>),
>;

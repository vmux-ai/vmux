use bevy::ecs::system::Commands;
use bevy::prelude::*;
use vmux_api::open_target::PaneDirection;
use vmux_ecs::{EntityTarget, Operation, OperationRetained, OperationState, Order};

use crate::pane::{OpenBesideRequest, Pane};
use crate::stack::Stack;

pub(crate) use query::PlacementQuery;

mod commit;
mod fit;
mod query;

pub struct PlacementPlugin;

impl Plugin for PlacementPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Sequence>()
            .add_message::<OpenBesideRequest>()
            .add_message::<vmux_ecs::PageOpenRequest>()
            .add_message::<vmux_ecs::agent::AgentCommandResponse>()
            .add_observer(admit_stack)
            .add_systems(Startup, ensure_counter.after(crate::LayoutStartupSet::Post))
            .add_systems(
                Update,
                admit_open
                    .in_set(PlacementAdmissionSet)
                    .in_set(crate::host::command::LayoutRequestSet::Handle)
                    .after(vmux_ecs::agent::AgentRequestApplySet),
            )
            .add_plugins(commit::PlacementCommitPlugin);
    }
}

fn ensure_counter(counters: Query<(), With<crate::pane::SpawnCounter>>, mut commands: Commands) {
    if counters.is_empty() {
        commands.spawn((
            Name::new("Pane spawn counter"),
            crate::pane::SpawnCounter::default(),
        ));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlacementAdmissionSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlacementCommitSet;

#[derive(EntityEvent, Clone)]
pub struct PlaceStackRequest {
    #[event_target]
    pub operation: Entity,
    pub stack: Entity,
    pub anchor: Entity,
    pub url: String,
    pub direction: Option<PaneDirection>,
    pub automatic: bool,
    pub primary_anchor: bool,
    pub focus: bool,
}

#[derive(EntityEvent)]
pub struct StackPlaced {
    #[event_target]
    pub operation: Entity,
    pub stack: Entity,
    pub result: Result<Entity, String>,
}

#[derive(EntityEvent)]
pub struct PlacementStarting {
    #[event_target]
    pub operation: Entity,
}

#[derive(Component, Clone)]
struct OpenIntent {
    url: String,
    direction: Option<PaneDirection>,
    request_id: Option<[u8; 16]>,
    focus: bool,
}

#[derive(Component, Clone)]
struct StackIntent {
    url: String,
    direction: Option<PaneDirection>,
    automatic: bool,
    primary_anchor: bool,
    focus: bool,
}

#[derive(Component)]
struct Pending;

#[derive(Component)]
struct Routed;

#[derive(Component)]
struct CreatedStack;

#[derive(Component)]
struct PreviousNavigation(Option<vmux_ecs::PageOpenId>);

#[derive(Component)]
struct Unplaced;

#[derive(Resource, Default)]
struct Sequence(u32);

struct SequenceMut<'a>(&'a mut Sequence);

impl SequenceMut<'_> {
    fn next(&mut self) -> Order {
        self.0.0 = self
            .0
            .0
            .checked_add(1)
            .expect("placement admission sequence exhausted");
        Order(self.0.0)
    }
}

fn admit_open(
    mut requests: MessageReader<OpenBesideRequest>,
    layout: PlacementQuery,
    mut sequence: ResMut<Sequence>,
    mut commands: Commands,
    mut responses: MessageWriter<vmux_ecs::agent::AgentCommandResponse>,
) {
    for request in requests.read() {
        let Some(scope) = layout.scope(request.pane) else {
            if let Some(request_id) = request.request_id {
                responses.write(
                    vmux_ecs::agent::AgentReply::new(vmux_api::protocol::AgentRequestId(
                        request_id,
                    ))
                    .response(vmux_api::protocol::AgentCommandResult::Error(
                        "placement source is unavailable".into(),
                    )),
                );
            }
            continue;
        };
        commands.spawn((
            Name::new("Place opened page"),
            Operation::bundle("layout.place-page").expect("fixed placement operation"),
            OperationRetained,
            EntityTarget::<Pane>::new(request.pane),
            scope,
            SequenceMut(&mut sequence).next(),
            OpenIntent {
                url: request.url.clone(),
                direction: request.direction,
                request_id: request.request_id,
                focus: request.focus,
            },
            Pending,
        ));
    }
}

fn admit_stack(
    request: On<PlaceStackRequest>,
    layout: PlacementQuery,
    states: Query<&OperationState>,
    mut sequence: ResMut<Sequence>,
    mut commands: Commands,
) {
    let request = request.event();
    let valid = states
        .get(request.operation)
        .is_ok_and(|state| matches!(state, OperationState::Pending | OperationState::Running));
    let scope = layout.scope(request.anchor);
    if !valid
        || scope.is_none()
        || !layout.stack_exists(request.stack)
        || layout.parent(request.stack).is_some()
    {
        commands.trigger(StackPlaced {
            operation: request.operation,
            stack: request.stack,
            result: Err("placement source is unavailable".into()),
        });
        return;
    }
    commands.entity(request.operation).insert((
        SequenceMut(&mut sequence).next(),
        EntityTarget::<Pane>::new(request.anchor),
        EntityTarget::<Stack>::new(request.stack),
        scope.unwrap(),
        StackIntent {
            url: request.url.clone(),
            direction: request.direction,
            automatic: request.automatic,
            primary_anchor: request.primary_anchor,
            focus: request.focus,
        },
        Pending,
    ));
    commands.entity(request.stack).insert(Unplaced);
}

#[cfg(test)]
mod tests;

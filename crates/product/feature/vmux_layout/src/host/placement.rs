use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use vmux_api::open_target::PaneDirection;
pub use vmux_contract::layout::pane::{
    PlaceStackRequest, PlacementAdmissionSet, PlacementCommitSet, PlacementStarting, StackPlaced,
};
use vmux_ecs::{EntityTarget, OperationBundle, OperationRetained, OperationState, Order};

use crate::pane::{OpenBesideRequest, Pane};
use crate::stack::Stack;

pub(crate) use query::{PlacementPolicy, PlacementStacks, PlacementTopology};

mod commit;
mod fit;
mod query;

pub struct PlacementPlugin;

impl Plugin for PlacementPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Sequence>()
            .add_message::<OpenBesideRequest>()
            .add_message::<vmux_ecs::PageOpenRequest>()
            .add_message::<vmux_contract::agent::AgentCommandResponse>()
            .add_observer(admit_stack)
            .add_systems(Startup, ensure_counter.after(crate::LayoutStartupSet::Post))
            .add_systems(
                Update,
                admit_open
                    .in_set(PlacementAdmissionSet)
                    .in_set(crate::host::command::LayoutRequestSet::Handle)
                    .after(vmux_contract::agent::AgentRequestApplySet),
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

fn admit_open(
    mut requests: PopulatedMessageReader<OpenBesideRequest>,
    topology: PlacementTopology,
    mut sequence: ResMut<Sequence>,
    mut commands: Commands,
    mut responses: MessageWriter<vmux_contract::agent::AgentCommandResponse>,
) {
    for request in requests.read() {
        let Some(scope) = topology.scope(request.pane) else {
            if let Some(request_id) = request.request_id {
                responses.write(
                    vmux_contract::agent::AgentReply::new(vmux_api::protocol::AgentRequestId(
                        request_id,
                    ))
                    .response(vmux_api::protocol::AgentCommandResult::Error(
                        "placement source is unavailable".into(),
                    )),
                );
            }
            continue;
        };
        sequence.0 = sequence
            .0
            .checked_add(1)
            .expect("placement admission sequence exhausted");
        commands.spawn((
            Name::new("Place opened page"),
            OperationBundle::try_new("layout.place-page").expect("fixed placement operation"),
            OperationRetained,
            EntityTarget::<Pane>::new(request.pane),
            scope,
            Order(sequence.0),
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
    topology: PlacementTopology,
    stacks: Query<(), With<Stack>>,
    states: Query<&OperationState>,
    mut sequence: ResMut<Sequence>,
    mut commands: Commands,
) {
    let request = request.event();
    let valid = states
        .get(request.operation)
        .is_ok_and(|state| matches!(state, OperationState::Pending | OperationState::Running));
    let scope = topology.scope(request.anchor);
    if !valid
        || scope.is_none()
        || !stacks.contains(request.stack)
        || topology.parent(request.stack).is_some()
    {
        commands.trigger(StackPlaced {
            operation: request.operation,
            stack: request.stack,
            result: Err("placement source is unavailable".into()),
        });
        return;
    }
    sequence.0 = sequence
        .0
        .checked_add(1)
        .expect("placement admission sequence exhausted");
    commands.entity(request.operation).insert((
        Order(sequence.0),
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

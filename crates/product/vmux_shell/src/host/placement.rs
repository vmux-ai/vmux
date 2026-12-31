use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use vmux_api::open_target::PaneDirection;
use vmux_api::protocol::{AgentCommandResult, AgentRequestId};
use vmux_contract::agent::{AgentCommandResponse, AgentReply, AgentRequestApplySet};
pub use vmux_contract::layout::pane::{
    PlaceStackRequest, PlacementAdmissionSet, PlacementCommitSet, PlacementStarting, StackPlaced,
};
use vmux_ecs::{
    EntityTarget, OperationBundle, OperationRetained, OperationState, Order, PageOpenRequest,
};

use crate::LayoutStartupSet;
use crate::host::command::LayoutRequestSet;
use crate::pane::{OpenBesideRequest, Pane, SpawnCounter};
use crate::stack::Stack;

use query::{Scope, TopologyNode};

mod commit;
mod fit;
mod query;

pub struct PlacementPlugin;

impl Plugin for PlacementPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Sequence>()
            .add_message::<OpenBesideRequest>()
            .add_message::<PageOpenRequest>()
            .add_message::<AgentCommandResponse>()
            .add_observer(admit_stack)
            .add_systems(Startup, ensure_counter.after(LayoutStartupSet::Post))
            .add_systems(
                Update,
                admit_open
                    .in_set(PlacementAdmissionSet)
                    .in_set(LayoutRequestSet::Handle)
                    .after(AgentRequestApplySet),
            )
            .add_plugins((query::PlacementResolvePlugin, commit::PlacementCommitPlugin));
    }
}

fn ensure_counter(counters: Query<(), With<SpawnCounter>>, mut commands: Commands) {
    if counters.is_empty() {
        commands.spawn((Name::new("Pane spawn counter"), SpawnCounter::default()));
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
    nodes: Query<TopologyNode>,
    mut sequence: ResMut<Sequence>,
    mut commands: Commands,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    for request in requests.read() {
        let scope = if nodes.get(request.pane).is_ok_and(|n| n.pane) {
            let mut scope = Scope::default();
            let mut current = request.pane;
            let mut found = None;
            for _ in 0..128 {
                let Ok(node) = nodes.get(current) else {
                    break;
                };
                if node.tab {
                    scope.tab = Some(current);
                }
                if node.space {
                    scope.space = Some(current);
                }
                if let Some(host) = node.host {
                    scope.window = Some(host.0);
                }
                let Some(parent) = node.parent else {
                    found = Some(scope);
                    break;
                };
                current = parent.parent();
            }
            found
        } else {
            None
        };
        let scope_and_next = scope
            .ok_or("placement source is unavailable")
            .and_then(|scope| {
                sequence
                    .0
                    .checked_add(1)
                    .map(|next| (scope, next))
                    .ok_or("placement admission sequence exhausted")
            });
        let (scope, next) = match scope_and_next {
            Ok(pair) => pair,
            Err(message) => {
                if let Some(request_id) = request.request_id {
                    responses.write(
                        AgentReply::new(AgentRequestId(request_id))
                            .response(AgentCommandResult::Error(message.into())),
                    );
                }
                continue;
            }
        };
        sequence.0 = next;
        commands.spawn((
            Name::new("Place opened page"),
            OperationBundle::named("layout.place-page"),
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
    nodes: Query<TopologyNode>,
    states: Query<&OperationState>,
    mut sequence: ResMut<Sequence>,
    mut commands: Commands,
) {
    let request = request.event();
    let valid = states
        .get(request.operation)
        .is_ok_and(|state| matches!(state, OperationState::Pending | OperationState::Running));
    let stack_ready = nodes
        .get(request.stack)
        .is_ok_and(|n| n.stack && n.parent.is_none());
    let scope = if valid && stack_ready && nodes.get(request.anchor).is_ok_and(|n| n.pane) {
        let mut scope = Scope::default();
        let mut current = request.anchor;
        let mut found = None;
        for _ in 0..128 {
            let Ok(node) = nodes.get(current) else {
                break;
            };
            if node.tab {
                scope.tab = Some(current);
            }
            if node.space {
                scope.space = Some(current);
            }
            if let Some(host) = node.host {
                scope.window = Some(host.0);
            }
            let Some(parent) = node.parent else {
                found = Some(scope);
                break;
            };
            current = parent.parent();
        }
        found
    } else {
        None
    };
    let Some(scope) = scope else {
        commands.trigger(StackPlaced {
            operation: request.operation,
            stack: request.stack,
            result: Err("placement source is unavailable".into()),
        });
        return;
    };
    let Some(next) = sequence.0.checked_add(1) else {
        commands.trigger(StackPlaced {
            operation: request.operation,
            stack: request.stack,
            result: Err("placement admission sequence exhausted".into()),
        });
        return;
    };
    sequence.0 = next;
    commands.entity(request.operation).insert((
        Order(sequence.0),
        EntityTarget::<Pane>::new(request.anchor),
        EntityTarget::<Stack>::new(request.stack),
        scope,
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

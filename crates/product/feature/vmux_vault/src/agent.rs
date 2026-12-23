use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentQueryResult, AgentRequestId, ClientMessage};
use vmux_ecs::service::ServiceRequest;
use vmux_ecs::{AtGeneration, Generation, GenerationSet, OperationTarget, Stale};
use vmux_tool::{ToolQueryAppExt, ToolQueryMessage};

use crate::host::key::VaultNamespace;
use crate::tool::{AgentVaultStatus, VaultToolPlugin};

pub(super) struct VaultAgentPlugin;

impl Plugin for VaultAgentPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(VaultToolPlugin)
            .add_tool_query::<AgentVaultStatus>()
            .add_systems(
                PostUpdate,
                (
                    collect_queries
                        .pipe(send_status_replies)
                        .run_if(on_message::<ToolQueryMessage<AgentVaultStatus>>),
                    answer_queries
                        .pipe(send_status_replies)
                        .run_if(any_with_component::<PendingVaultStatus>),
                )
                    .chain()
                    .after(GenerationSet::of::<VaultNamespace>()),
            );
    }
}

#[derive(Component)]
struct PendingVaultStatus(AgentRequestId);

fn collect_queries(
    mut requests: MessageReader<ToolQueryMessage<AgentVaultStatus>>,
    registry: Query<(Entity, &Generation<VaultNamespace>), With<crate::host::VaultRegistry>>,
    mut commands: Commands,
) -> Vec<(AgentRequestId, Result<String, String>)> {
    let mut replies = Vec::new();
    for request in requests.read() {
        let Ok((namespace, generation)) = registry.single() else {
            replies.push((
                request.request_id,
                Err("Vault status is unavailable".to_string()),
            ));
            continue;
        };
        commands.spawn((
            PendingVaultStatus(request.request_id),
            OperationTarget::new(namespace),
            vmux_ecs::GenerationOps(*generation).snapshot(),
        ));
    }
    replies
}

fn answer_queries(
    requests: Query<(
        Entity,
        &PendingVaultStatus,
        &OperationTarget,
        &AtGeneration<VaultNamespace>,
        Has<Stale<VaultNamespace>>,
    )>,
    registry: Query<(
        &crate::host::VaultRegistry,
        Option<&crate::host::VaultStatusProjection>,
        &Generation<VaultNamespace>,
    )>,
    mut commands: Commands,
) -> Vec<(AgentRequestId, Result<String, String>)> {
    let mut replies = Vec::new();
    for (entity, request, target, accepted, stale) in &requests {
        let result = if stale {
            Err("Vault status owner replaced".to_string())
        } else {
            match registry.get(target.entity()) {
                Ok((_, _, generation))
                    if vmux_ecs::AtGenerationOps(*accepted).is_stale(*generation) =>
                {
                    Err("Vault status owner replaced".to_string())
                }
                Ok((state, Some(status), _)) if state.loaded && !state.dirty => {
                    serde_json::to_string_pretty(&status.0).map_err(|error| error.to_string())
                }
                Ok(_) => continue,
                Err(_) => Err("Vault status owner retired".to_string()),
            }
        };
        replies.push((request.0, result));
        commands.entity(entity).despawn();
    }
    replies
}

fn send_status_replies(
    In(replies): In<Vec<(AgentRequestId, Result<String, String>)>>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for (request_id, result) in replies {
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::text(request_id, result),
        )));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{VaultRegistry, VaultStatusProjection};
    use bevy_ecs::message::Messages;

    struct StatusScenario {
        app: App,
        namespace: Entity,
    }

    impl StatusScenario {
        fn new() -> Self {
            let mut app = App::new();
            app.add_plugins((
                vmux_ecs::GenerationPlugin::<VaultNamespace>::default(),
                VaultAgentPlugin,
            ));
            let namespace = app
                .world_mut()
                .spawn((
                    VaultRegistry::default(),
                    Generation::<VaultNamespace>::default(),
                ))
                .id();
            Self { app, namespace }
        }

        fn query(&mut self, id: u8) {
            self.app.world_mut().write_message(ToolQueryMessage {
                request_id: AgentRequestId([id; 16]),
                payload: AgentVaultStatus,
            });
            self.app.update();
        }

        fn publish(&mut self) {
            let observed = crate::storage::VaultStatus {
                root: std::path::PathBuf::from("/isolated/vault"),
                initialized: true,
                encrypted: true,
                unlocked: true,
                remote: "https://example.invalid/vault.git".to_string(),
                dirty: 2,
                ..Default::default()
            };
            let snapshot = crate::state::VaultSnapshot {
                initialized: true,
                encrypted: true,
                unlocked: true,
                dirty: 2,
                ..Default::default()
            };
            let mut registry = self
                .app
                .world_mut()
                .get_mut::<VaultRegistry>(self.namespace)
                .unwrap();
            registry.snapshot = snapshot;
            registry.dirty = false;
            registry.loaded = true;
            registry.revision = registry.revision.wrapping_add(1);
            self.app
                .world_mut()
                .entity_mut(self.namespace)
                .insert(VaultStatusProjection(observed.snapshot()));
        }

        fn replies(&mut self) -> Vec<AgentQueryResult> {
            self.app
                .world_mut()
                .resource_mut::<Messages<ServiceRequest>>()
                .drain()
                .filter_map(|request| match request.0 {
                    ClientMessage::AgentQueryResult(result) => Some(result),
                    _ => None,
                })
                .collect()
        }
    }

    #[test]
    fn status_queries_wait_for_a_current_canonical_observation() {
        let mut scenario = StatusScenario::new();
        scenario.query(1);
        assert!(scenario.replies().is_empty());
        scenario.publish();
        scenario.app.update();
        let replies = scenario.replies();
        assert_eq!(replies.len(), 1);
        assert_eq!(replies[0].request_id, AgentRequestId([1; 16]));
        assert!(!replies[0].is_error);
        let data: serde_json::Value = serde_json::from_str(&replies[0].content).unwrap();
        assert_eq!(data["connected"], true);
        assert_eq!(data["localChanges"], 2);
        assert_eq!(data["syncNeeded"], true);
    }

    #[test]
    fn a_replaced_namespace_cannot_answer_an_old_query() {
        let mut scenario = StatusScenario::new();
        scenario.query(2);
        assert!(scenario.replies().is_empty());
        {
            let g = &mut scenario
                .app
                .world_mut()
                .get_mut::<Generation<VaultNamespace>>(scenario.namespace)
                .unwrap();
            g.value = g.value.saturating_add(1);
            g.value
        };
        scenario.publish();
        scenario.app.update();
        let replies = scenario.replies();
        assert_eq!(replies.len(), 1);
        assert_eq!(replies[0].request_id, AgentRequestId([2; 16]));
        assert!(replies[0].is_error);
    }
}

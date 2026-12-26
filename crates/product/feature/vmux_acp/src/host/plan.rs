use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::service::ServiceMessageSet;
use vmux_contract::session::{AgentId, PlanSource, PlanUpdateReceived, Session, SessionId};

use crate::AcpSessionId;
use crate::host::event::AcpSessionPlanUpdated;

pub(super) struct PlanPlugin;

impl Plugin for PlanPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<AcpSessionPlanUpdated>()
            .add_systems(Update, ingest.after(ServiceMessageSet));
    }
}

fn ingest(
    mut reader: PopulatedMessageReader<AcpSessionPlanUpdated>,
    sessions: Query<(&SessionId, Option<&AgentId>, Option<&AcpSessionId>), With<Session>>,
    mut updates: MessageWriter<PlanUpdateReceived>,
) {
    for event in reader.read() {
        let matched = sessions.iter().find(|(session_id, _, acp_id)| {
            session_id.0 == event.sid || acp_id.is_some_and(|id| id.0 == event.sid)
        });
        let Some((session_id, agent_id, _)) = matched else {
            continue;
        };
        let provider = match agent_id {
            Some(agent) if !agent.0.is_empty() => format!("acp:{}", agent.0),
            _ if !event.provider.is_empty() => event.provider.clone(),
            _ => "acp".to_string(),
        };
        updates.write(PlanUpdateReceived {
            session: session_id.clone(),
            generation: event.generation,
            source: PlanSource {
                provider,
                conversation_id: event.conversation_id.clone(),
                agent_scope: "root".to_string(),
            },
            entries: event.entries.clone(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_api::session::{PlanEntryUpdate, PlanItemPriority, PlanItemStatus, PlanSummary};

    #[test]
    fn acp_plan_updates_normalize_into_canonical_session_plan() {
        let mut app = App::new();
        app.add_plugins((vmux_session::DomainPlugin, PlanPlugin));
        let session = app
            .world_mut()
            .spawn((
                Session,
                SessionId("sess-acp-1".to_string()),
                AgentId("codex".to_string()),
                Name::new("ACP Plan"),
            ))
            .id();
        app.world_mut().write_message(AcpSessionPlanUpdated {
            sid: "sess-acp-1".to_string(),
            generation: 2,
            provider: "acp".to_string(),
            conversation_id: "sess-acp-1".to_string(),
            entries: vec![
                PlanEntryUpdate {
                    content: "Inspect".to_string(),
                    status: PlanItemStatus::Completed,
                    priority: Some(PlanItemPriority::High),
                    source_item_id: None,
                },
                PlanEntryUpdate {
                    content: "Implement".to_string(),
                    status: PlanItemStatus::InProgress,
                    priority: Some(PlanItemPriority::Medium),
                    source_item_id: None,
                },
            ],
        });
        app.update();
        app.update();

        let summary = app.world().get::<PlanSummary>(session).cloned().unwrap();
        assert_eq!(summary.revision, 1);
        assert_eq!(summary.completed, 1);
        assert_eq!(summary.total, 2);
        assert_eq!(summary.current_item.as_deref(), Some("Implement"));
    }
}

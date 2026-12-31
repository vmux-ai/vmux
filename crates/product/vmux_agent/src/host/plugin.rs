use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::service::ServiceMessageSet;
use vmux_contract::agent::SwapStackSession;
use vmux_contract::notify::{AgentAttention, BellReceived, OsNotify};
#[cfg(test)]
use vmux_contract::session::Route;
#[cfg(test)]
use vmux_contract::session::surface::SessionView;
use vmux_contract::session::{AgentId, PlanSource, PlanUpdateReceived, Session, SessionId};
use vmux_contract::store::WorkspaceStoredPlugin;
#[cfg(test)]
use vmux_contract::{PageNavigation, PageOpenDeferred, PageOpenHandled, PageOpenTask};
#[cfg(test)]
use vmux_ecs::{EntityTarget, EntityTargetOps, PageMetadata};
use vmux_ecs::{PageOpenRequest, PageOpenSet};

use super::acp::environment::{AcpEnvConfig, ProcessAcpEnv};
use super::attach::{AttachSession, AttachSessionView, PrepareAttachment, PreparedAttachment};
#[cfg(test)]
use super::attachment::DeferredAttachmentPrompt;
use super::attachment::PendingAcpAgentAttachment;
use super::navigation::SwapSet;
use crate::AcpSessionId;
use crate::host::event::{AcpSessionPlanUpdated, AgentRequestInput, AgentToolCallRequest};

pub struct AcpPlugin;

impl Plugin for AcpPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .get_resource_or_insert_with(|| AcpEnvConfig::from(ProcessAcpEnv));
        app.add_plugins(crate::AgentSettingsPlugin)
            .add_plugins((
                super::acp::ConfigPlugin,
                super::runtime::RuntimePlugin,
                super::command_bar::CommandBarPlugin,
                super::approval::ApprovalPlugin,
                super::attention::AttentionPlugin,
                super::command::CommandPlugin,
                super::continuation::ContinuationPlugin,
                super::external::ExternalPlugin,
                super::follow::FollowPlugin,
                super::handoff::HandoffPlugin,
                super::ingress::IngressPlugin,
                super::navigation::NavigationPlugin,
                super::tidy::TidyPlugin,
                super::toast::ToastPlugin,
            ))
            .add_plugins((
                super::onboarding::OnboardingPlugin,
                super::local_models::LocalModelsPlugin,
                super::credentials::CredentialsPlugin,
                super::settings_update::SettingsUpdatePlugin,
                crate::SettingToolPlugin,
                WorkspaceStoredPlugin::<AcpSessionId>::default(),
            ))
            .add_message::<AcpSessionPlanUpdated>()
            .add_message::<AgentRequestInput>()
            .add_message::<AgentToolCallRequest>()
            .add_message::<SwapStackSession>()
            .add_message::<BellReceived>()
            .add_message::<AgentAttention>()
            .add_message::<OsNotify>()
            .add_systems(
                Update,
                (
                    attach
                        .after(PageOpenSet::HandleKnownPages)
                        .after(SwapSet)
                        .before(PageOpenSet::Respond),
                    ingest.after(ServiceMessageSet),
                ),
            )
            .init_resource::<Messages<PageOpenRequest>>();
    }
}

fn attach(world: &mut World, pending: &mut QueryState<Entity, Added<PendingAcpAgentAttachment>>) {
    let operations: Vec<Entity> = pending.iter(world).collect();
    for operation in operations {
        PrepareAttachment(operation).apply(world);
        if world.get::<PreparedAttachment>(operation).is_some() {
            AttachSession(operation).apply(world);
            AttachSessionView(operation).apply(world);
        }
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
mod tests;

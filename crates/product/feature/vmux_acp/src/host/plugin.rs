use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::service::ServiceMessageSet;
use vmux_contract::agent::SwapStackSession;
use vmux_contract::launcher::StartInlineTransition;
use vmux_contract::notify::{AgentAttention, BellReceived, OsNotify};
use vmux_contract::session::surface::SessionView;
use vmux_contract::session::{AgentId, PlanSource, PlanUpdateReceived, Route, Session, SessionId};
use vmux_contract::store::WorkspaceStoredPlugin;
use vmux_contract::{PageNavigation, PageOpenDeferred, PageOpenHandled, PageOpenTask};
use vmux_ecs::{EntityTarget, EntityTargetOps, PageMetadata, PageOpenRequest, PageOpenSet};
use vmux_i18n::{TranslationValue, translate_with};

use super::attach::AttachWorld;
use super::attach_view::AttachView;
use super::attachment::{
    AcpAttachmentIcon, AcpId, AcpResume, AgentName, DeferredAttachmentPrompt,
    PendingAcpAgentAttachment, SessionName, SessionTarget, StackTarget, WorkingDirectory,
};
use super::navigation::SwapSet;
use crate::AcpSessionId;
use crate::host::event::{AcpSessionPlanUpdated, AgentRequestInput, AgentToolCallRequest};

pub struct AcpPlugin;

impl Plugin for AcpPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut().get_resource_or_insert_with(|| {
            super::acp::environment::AcpEnvConfig::from(super::acp::environment::ProcessAcpEnv)
        });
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

fn attach(
    attachments: Query<
        (
            Entity,
            &SessionTarget,
            &StackTarget,
            &SessionName,
            &AgentName,
            &AcpId,
            &SessionId,
            &WorkingDirectory,
            &AcpAttachmentIcon,
            &AcpResume,
            Option<&EntityTarget<PageOpenTask>>,
            Option<&EntityTarget<SessionView>>,
            Option<&PageNavigation>,
            Option<&DeferredAttachmentPrompt>,
        ),
        Added<PendingAcpAgentAttachment>,
    >,
    mut world: AttachWorld,
    mut view: AttachView,
) {
    for (
        operation,
        SessionTarget(session_entity),
        StackTarget(stack),
        SessionName(session_name),
        AgentName(agent_name),
        AcpId(agent_id),
        SessionId(sid),
        WorkingDirectory(cwd),
        AcpAttachmentIcon(icon),
        AcpResume(resume),
        open_task,
        webview,
        navigation,
        prompt,
    ) in &attachments
    {
        let (session_entity, stack) = (*session_entity, *stack);
        if !world.sessions.contains(session_entity)
            || !world.entities.contains(stack)
            || navigation.is_some_and(|n| world.navigations.get(stack).ok() != Some(n))
        {
            world.commands.entity(operation).despawn();
            continue;
        }
        let open_id = open_task.map(|t| EntityTargetOps(*t).entity());
        let setup = open_id
            .and_then(|id| world.open_tasks.get(id).ok())
            .is_some_and(|task| Route::parse(&task.url) == Some(Route::Setup));
        let url = if setup {
            Route::Setup.url("vmux")
        } else {
            Route::Session(SessionId(sid.to_string())).url("vmux")
        };
        let title = if setup {
            let args = [("agent", TranslationValue::String(agent_name))];
            translate_with("onboarding-setup-agent", &args)
        } else {
            session_name.to_string()
        };
        let page_metadata = PageMetadata {
            url: url.clone(),
            title,
            bg_color: None,
            icon: icon.clone(),
        };
        let profile_icon = (!icon.favicon_url().is_empty()).then(|| icon.favicon_url().to_string());
        world.sync_tab_workspace(stack, cwd);
        world
            .commands
            .entity(stack)
            .insert(EntityTarget::<Session>::new(session_entity));
        if navigation.is_none() {
            world.commands.entity(stack).insert(page_metadata.clone());
        }
        let transition_view = webview.map(|webview| EntityTargetOps(*webview).entity());
        if transition_view.is_some()
            && let Ok(stack_children) = view.children.get(stack)
        {
            for child in stack_children.iter() {
                if Some(child) != transition_view {
                    view.commands.entity(child).despawn();
                }
            }
        }
        let anchor = world.attach_session(
            (session_entity, stack),
            (session_name, agent_name, agent_id, sid),
            cwd,
            (profile_icon, resume.clone()),
            prompt,
        );
        view.attach(
            stack,
            (&url, session_name, icon, page_metadata),
            (setup, anchor),
            (webview, navigation),
        );
        view.commands
            .entity(stack)
            .remove::<StartInlineTransition>();
        if let Some(id) = open_id
            && let Ok(mut task) = view.commands.get_entity(id)
        {
            task.remove::<PageOpenDeferred>().insert(PageOpenHandled);
        }
        view.commands.entity(operation).despawn();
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

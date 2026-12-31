use bevy_ecs::prelude::*;
use bevy_ecs::system::RunSystemOnce;
use bevy_time::Time;
use vmux_api::protocol::ProcessId;
use vmux_api::session::SessionRouteUrl;
use vmux_contract::agent::AgentSessionRoot;
use vmux_contract::launcher::{HostsLauncher, StartInlineTransition, StartInlineTransitionView};
use vmux_contract::layout::surface::{HostedPageBundle, SurfaceBlocked, SurfaceHandoff};
use vmux_contract::layout::tab::{Tab, TabWorkspace};
use vmux_contract::session::surface::{
    SessionCatalogView, SessionManagerView, SessionView, SetupTarget, SetupView,
};
use vmux_contract::session::{
    AgentConversationTitle, AgentId, Authentication, Preparation, PreparationPhase, PromptQueue,
    QueuedPrompts, Route, RunState, Session, SessionId, TitlePending, Transcripts, mutation,
};
use vmux_contract::{
    PageNavigation, PageOpenDeferred, PageOpenHandled, PageOpenTask, PendingPrompt,
    PendingPromptAttachments, team,
};
use vmux_ecs::page::PageReady;
use vmux_ecs::{EntityTarget, Loading, PageMetadata, ProcessAnchor};
use vmux_flex::Visibility;
use vmux_i18n::{TranslationValue, translate_with};

pub(super) use super::attachment::AcpAgentAttachment;
use super::attachment::{
    AcpAttachmentIcon, AcpId, AcpResume, AgentName, DeferredAttachmentPrompt, SessionName,
    SessionTarget, StackTarget, WorkingDirectory,
};
use super::navigation::{InlineTransitionSnapshot, PreparingAgentChatView};
use super::page_opener::RetryRequested;
use crate::AcpSessionId;

#[derive(Component)]
pub(super) struct PreparedAttachment {
    url: String,
    page_metadata: PageMetadata,
    profile_icon: Option<String>,
    setup: bool,
    open_id: Option<Entity>,
    anchor: ProcessId,
}

pub(super) struct PrepareAttachment(pub(super) Entity);

impl Command for PrepareAttachment {
    type Out = ();

    fn apply(self, world: &mut World) {
        let op = self.0;
        let Ok(ent) = world.get_entity(op) else {
            return;
        };
        let Some(&SessionTarget(session_entity)) = ent.get::<SessionTarget>() else {
            return;
        };
        let Some(&StackTarget(stack)) = ent.get::<StackTarget>() else {
            return;
        };
        let (Some(sn), Some(an), Some(sid), Some(cwd), Some(ic)) = (
            ent.get::<SessionName>(),
            ent.get::<AgentName>(),
            ent.get::<SessionId>(),
            ent.get::<WorkingDirectory>(),
            ent.get::<AcpAttachmentIcon>(),
        ) else {
            return;
        };
        let open_id = ent
            .get::<EntityTarget<PageOpenTask>>()
            .map(|t| Entity::from(*t));
        let navigation = ent.get::<PageNavigation>().copied();
        let (session_name, agent_name, sid, cwd, icon) = (
            sn.0.clone(),
            an.0.clone(),
            sid.0.clone(),
            cwd.0.clone(),
            ic.0.clone(),
        );
        if world.get::<Session>(session_entity).is_none()
            || world.get_entity(stack).is_err()
            || navigation.is_some_and(|n| world.get::<PageNavigation>(stack).copied() != Some(n))
        {
            world.despawn(op);
            return;
        }
        let setup = open_id
            .and_then(|id| world.get::<PageOpenTask>(id))
            .is_some_and(|task| Route::try_from(task.url.as_str()).ok() == Some(Route::Setup));
        let url = if setup {
            String::from(SessionRouteUrl(&Route::Setup, "vmux"))
        } else {
            String::from(SessionRouteUrl(&Route::Session(SessionId(sid)), "vmux"))
        };
        let title = if setup {
            translate_with(
                "onboarding-setup-agent",
                &[("agent", TranslationValue::String(&agent_name))],
            )
        } else {
            session_name
        };
        let page_metadata = PageMetadata {
            url: url.clone(),
            title,
            bg_color: None,
            icon: icon.clone(),
        };
        let profile_icon = (!icon.as_ref().is_empty()).then(|| icon.as_ref().to_string());
        let mut ancestor = stack;
        while let Ok(mut ent) = world.get_entity_mut(ancestor) {
            if let Some(mut tab) = ent.get_mut::<Tab>() {
                let dir = cwd.to_string_lossy().into_owned();
                tab.startup_dir = Some(dir.clone());
                if let Some(mut workspace) = ent.get_mut::<TabWorkspace>() {
                    workspace.project_dir.clone_from(&dir);
                } else {
                    ent.insert(TabWorkspace { project_dir: dir });
                }
                break;
            }
            let Some(parent) = ent.get::<ChildOf>().map(ChildOf::parent) else {
                break;
            };
            ancestor = parent;
        }
        if let Ok(mut stack_ent) = world.get_entity_mut(stack) {
            stack_ent.insert(EntityTarget::<Session>::new(session_entity));
            if navigation.is_none() {
                stack_ent.insert(page_metadata.clone());
            }
        }
        if let Ok(mut op_ent) = world.get_entity_mut(op) {
            op_ent.insert(PreparedAttachment {
                url,
                page_metadata,
                profile_icon,
                setup,
                open_id,
                anchor: ProcessId::default(),
            });
        }
    }
}

pub(super) struct AttachSession(pub(super) Entity);

impl Command for AttachSession {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Ok(op) = world.get_entity(self.0) else {
            return;
        };
        let (Some(prep), Some(&SessionTarget(session)), Some(&StackTarget(stack))) = (
            op.get::<PreparedAttachment>(),
            op.get::<SessionTarget>(),
            op.get::<StackTarget>(),
        ) else {
            return;
        };
        let (Some(sn), Some(an), Some(aid), Some(sid), Some(cwd), Some(res)) = (
            op.get::<SessionName>(),
            op.get::<AgentName>(),
            op.get::<AcpId>(),
            op.get::<SessionId>(),
            op.get::<WorkingDirectory>(),
            op.get::<AcpResume>(),
        ) else {
            return;
        };
        let (anchor, icon) = (prep.anchor, prep.profile_icon.clone());
        let (session_name, agent_name, agent_id) = (sn.0.clone(), an.0.clone(), aid.0.clone());
        let (sid, cwd, resume) = (sid.0.clone(), cwd.0.clone(), res.0.clone());
        let prompt = op
            .get::<DeferredAttachmentPrompt>()
            .map(|p| (p.text.clone().unwrap_or_default(), p.attachments.clone()));
        let mut prompt_title_inserted = false;
        if let Some((text, attachments)) = prompt
            && (!text.trim().is_empty() || !attachments.is_empty())
        {
            if let Ok(title) = AgentConversationTitle::try_from(text.as_str())
                && let Ok(mut ent) = world.get_entity_mut(session)
            {
                ent.insert((title, TitlePending));
                prompt_title_inserted = true;
            }
            let _ = world.run_system_once_with(
                |In((session, text, attachments)), mut queues: QueuedPrompts| {
                    queues.enqueue(session, text, attachments, false);
                },
                (session, text, attachments),
            );
            if let Ok(mut stack_ent) = world.get_entity_mut(stack) {
                stack_ent.remove::<(PendingPrompt, PendingPromptAttachments)>();
            }
        }
        let profile = team::Profile {
            icon,
            ..team::Profile::from((agent_name.as_str(), agent_id.as_str()))
        };
        if let Ok(mut ent) = world.get_entity_mut(session) {
            let prep = Preparation {
                phase: PreparationPhase::Preparing,
                ..Default::default()
            };
            ent.remove::<RetryRequested>().insert((
                AgentSessionRoot,
                ProcessAnchor(anchor),
                RunState::Idle,
                prep,
                Authentication::default(),
                profile,
                team::Agent { sid: sid.clone() },
            ));
            ent.entry::<PromptQueue>().or_default();
        }
        let bind = mutation::Mutation {
            agent: Some(AgentId(agent_id)),
            cwd: Some(cwd),
            ..mutation::Mutation::from(mutation::MutationKind::BindAgent)
        };
        mutation::Request::from((SessionId(sid), bind)).apply(world);
        if let Some(resume) = resume {
            let empty = world
                .run_system_once(move |transcripts: Transcripts| {
                    transcripts.read(session, |t| t.messages.is_empty())
                })
                .unwrap_or(true);
            let has_title = world.get::<AgentConversationTitle>(session).is_some();
            if let Ok(mut ent) = world.get_entity_mut(session) {
                ent.insert(AcpSessionId(resume));
                if empty {
                    ent.insert(Loading);
                } else {
                    ent.remove::<Loading>();
                }
                if !prompt_title_inserted && !has_title {
                    ent.insert((AgentConversationTitle(session_name), TitlePending));
                }
            }
        } else if let Ok(mut ent) = world.get_entity_mut(session) {
            ent.remove::<(AcpSessionId, Loading)>();
        }
    }
}

pub(super) struct AttachSessionView(pub(super) Entity);

impl Command for AttachSessionView {
    type Out = ();

    fn apply(self, world: &mut World) {
        let operation = self.0;
        let Ok(op) = world.get_entity(operation) else {
            return;
        };
        let (Some(prep), Some(&StackTarget(stack)), Some(sn), Some(ic)) = (
            op.get::<PreparedAttachment>(),
            op.get::<StackTarget>(),
            op.get::<SessionName>(),
            op.get::<AcpAttachmentIcon>(),
        ) else {
            return;
        };
        let (url, page_metadata, setup, open_id, anchor) = (
            prep.url.clone(),
            prep.page_metadata.clone(),
            prep.setup,
            prep.open_id,
            prep.anchor,
        );
        let (session_name, icon) = (sn.0.clone(), ic.0.clone());
        let webview = op
            .get::<EntityTarget<SessionView>>()
            .map(|w| Entity::from(*w));
        let navigation = op.get::<PageNavigation>().copied();
        let view = if let Some(view) = webview {
            if let Some(children) = world.get::<Children>(stack) {
                let stale: Vec<Entity> = children.iter().filter(|&c| c != view).collect();
                for child in stale {
                    world.despawn(child);
                }
            }
            view
        } else if let Some(navigation) = navigation {
            let previous: Vec<Entity> = world
                .get::<Children>(stack)
                .map(|children| children.iter().collect())
                .unwrap_or_default();
            for &surface in &previous {
                if let Ok(mut ent) = world.get_entity_mut(surface) {
                    ent.insert(SurfaceBlocked);
                }
            }
            let elapsed = Time::elapsed(world.resource::<Time>());
            let handoff = SurfaceHandoff::from((previous, navigation.0, 0, elapsed));
            let mut bundle = HostedPageBundle::from((url.as_str(), session_name.as_str(), icon));
            bundle.visibility = Visibility::Hidden;
            world
                .spawn((bundle, handoff, SessionView, ChildOf(stack), anchor))
                .id()
        } else {
            world
                .spawn((
                    HostedPageBundle::from((url.as_str(), session_name.as_str(), icon)),
                    SessionView,
                    ChildOf(stack),
                    anchor,
                ))
                .id()
        };
        if let Ok(mut ent) = world.get_entity_mut(view) {
            ent.insert((page_metadata, anchor, SessionView))
                .remove::<(SessionManagerView, SessionCatalogView)>();
            if setup {
                ent.insert(SetupView);
            } else {
                ent.remove::<SetupView>();
            }
            if webview.is_some() {
                ent.remove::<(
                    PreparingAgentChatView,
                    InlineTransitionSnapshot,
                    StartInlineTransitionView,
                    HostsLauncher,
                    PageReady,
                )>();
            }
        }
        if let Ok(mut stack_ent) = world.get_entity_mut(stack) {
            if !setup {
                stack_ent.remove::<SetupTarget>();
            }
            stack_ent.remove::<StartInlineTransition>();
        }
        if let Some(id) = open_id
            && let Ok(mut task) = world.get_entity_mut(id)
        {
            task.remove::<PageOpenDeferred>().insert(PageOpenHandled);
        }
        world.despawn(operation);
    }
}

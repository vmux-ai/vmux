use std::task::Waker;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::Secret;
use vmux_api::protocol::ClientMessage;
use vmux_contract::session::onboarding::{
    ChatSaveKey, KeyEntryUiState, KeyPending, OnboardingSaveKey,
};
use vmux_contract::session::surface::{SessionManagerView, SessionViews};
use vmux_contract::session::{AgentId, Session, SessionId};
use vmux_ecs::{TaskPoll, UiEvent, UiIpcEventPlugin, UiStateWriter};
use vmux_transport::ServiceRequest;

use super::onboarding::{AgentCredential, AgentKey};
use crate::platform::{CredentialStorageSupport, CredentialWrite};

pub(super) struct CredentialsPlugin;

impl bevy_app::Plugin for CredentialsPlugin {
    fn build(&self, app: &mut App) {
        if !CredentialStorageSupport::from(()).0 {
            return;
        }
        app.add_plugins(UiIpcEventPlugin::<(OnboardingSaveKey, ChatSaveKey)>::default())
            .add_message::<vmux_contract::session::surface::RecoverPrompt>()
            .add_message::<KeySaveFinished>()
            .add_observer(save)
            .add_observer(replace)
            .add_systems(
                Update,
                (finish, recover_session, finish_ui)
                    .chain()
                    .after(super::onboarding::AvailabilitySet)
                    .before(super::onboarding::ProjectionSet),
            );
    }
}

#[derive(Message)]
struct KeySaveFinished {
    webview: Entity,
    agent: AgentId,
    session: Option<SessionId>,
    failed: bool,
}

#[derive(Component)]
struct Save {
    webview: Entity,
    session: Option<SessionId>,
    task: bevy_tasks::Task<Result<(), String>>,
}

impl TryFrom<(Entity, Option<SessionId>, &str, Secret, Option<Waker>)> for Save {
    type Error = ();

    fn try_from(
        (webview, session, agent_id, key, wake): (
            Entity,
            Option<SessionId>,
            &str,
            Secret,
            Option<Waker>,
        ),
    ) -> Result<Self, Self::Error> {
        let variable = AgentKey(agent_id).variable().ok_or(())?;
        if key.as_ref().trim().is_empty() {
            return Err(());
        }
        let task = bevy_tasks::IoTaskPool::get().spawn(async move {
            let result =
                CredentialWrite::try_from((variable, key.as_ref().trim().as_bytes())).map(|w| w.0);
            drop(key);
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        });
        Ok(Self {
            webview,
            session,
            task,
        })
    }
}

fn save(
    input: On<UiEvent<OnboardingSaveKey>>,
    views: Query<(), With<SessionManagerView>>,
    pending: Query<&Save>,
    mut progress: Query<&mut KeyPending>,
    mut writer: UiStateWriter<KeyEntryUiState>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let webview = input.event_target();
    if !views.contains(webview) || pending.iter().any(|save| save.webview == webview) {
        return;
    }
    let request = &input.event().payload;
    let Ok(mut progress) = progress.get_mut(webview) else {
        return;
    };
    if progress.0 {
        return;
    }
    let Ok(save) = Save::try_from((
        webview,
        None,
        request.agent_id.as_str(),
        request.key.clone(),
        wake.as_deref()
            .map(|wake: &vmux_ecs::JobWake| wake.0.clone()),
    )) else {
        return;
    };
    progress.0 = true;
    writer.push(
        webview,
        KeyEntryUiState {
            agent_id: request.agent_id.clone(),
            key_variable: AgentKey(&request.agent_id).input_variable(),
            pending: true,
            failed: false,
        },
    );
    commands.spawn((
        Name::new("Save agent key"),
        AgentId(request.agent_id.clone()),
        save,
    ));
}

fn replace(
    input: On<UiEvent<ChatSaveKey>>,
    views: SessionViews,
    sessions: Query<
        (
            &SessionId,
            &AgentId,
            &vmux_contract::session::RunState,
            Option<&vmux_contract::session::RunError>,
            Option<&vmux_contract::session::Authentication>,
        ),
        With<Session>,
    >,
    pending: Query<&Save>,
    mut progress: Query<&mut KeyPending>,
    mut writer: UiStateWriter<KeyEntryUiState>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let webview = input.event_target();
    if pending.iter().any(|save| save.webview == webview) {
        return;
    }
    let Some(entity) = views.session(webview) else {
        return;
    };
    let Ok((session, agent, state, error, authentication)) = sessions.get(entity) else {
        return;
    };
    let needs_credentials = matches!(state, vmux_contract::session::RunState::Errored)
        && error.is_some_and(|error| vmux_contract::session::Failure(&error.0).needs_credentials());
    if !needs_credentials && !authentication.is_some_and(|authentication| authentication.active) {
        return;
    }
    let Ok(mut progress) = progress.get_mut(webview) else {
        return;
    };
    if progress.0 {
        return;
    }
    let Ok(save) = Save::try_from((
        webview,
        Some(session.clone()),
        agent.0.as_str(),
        input.event().payload.key.clone(),
        wake.as_deref()
            .map(|wake: &vmux_ecs::JobWake| wake.0.clone()),
    )) else {
        return;
    };
    progress.0 = true;
    writer.push(
        webview,
        KeyEntryUiState {
            agent_id: agent.0.clone(),
            key_variable: AgentKey(&agent.0).input_variable(),
            pending: true,
            failed: false,
        },
    );
    commands.spawn((Name::new("Replace agent key"), agent.clone(), save));
}

fn finish(
    mut saves: Populated<(Entity, &AgentId, &mut Save)>,
    mut keys: Query<&mut AgentCredential>,
    mut progress: Query<&mut KeyPending>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut finished: MessageWriter<KeySaveFinished>,
    mut commands: Commands,
) {
    for (entity, agent, mut save) in &mut saves {
        let Some(result) = TaskPoll(wake.as_deref()).poll(&mut save.task) else {
            continue;
        };
        let failed = result.is_err();
        if let Err(error) = result {
            tracing::warn!("agent key could not be saved: {error}");
        } else if let Ok(mut keys) = keys.single_mut() {
            AgentKey(&agent.0).mark_saved(&mut keys);
        }
        finished.write(KeySaveFinished {
            webview: save.webview,
            agent: agent.clone(),
            session: save.session.clone(),
            failed,
        });
        if let Ok(mut progress) = progress.get_mut(save.webview) {
            progress.0 = false;
        }
        commands.entity(entity).despawn();
    }
}

fn recover_session(
    mut finished: PopulatedMessageReader<KeySaveFinished>,
    views: SessionViews,
    sessions: Query<
        (
            &SessionId,
            &AgentId,
            &vmux_contract::session::RunState,
            Option<&vmux_contract::session::RunError>,
            Option<&vmux_contract::session::Authentication>,
        ),
        With<Session>,
    >,
    transcripts: vmux_contract::session::Transcripts,
    queues: vmux_contract::session::QueuedPrompts,
    mut recoveries: MessageWriter<vmux_contract::session::surface::RecoverPrompt>,
    mut requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    for saved in finished.read() {
        if saved.failed {
            continue;
        }
        let Some(expected) = &saved.session else {
            continue;
        };
        let Some(current) = views.session(saved.webview) else {
            continue;
        };
        let Ok((session, current_agent, state, error, authentication)) = sessions.get(current)
        else {
            continue;
        };
        if session != expected || *current_agent != saved.agent {
            continue;
        }
        let needs_credentials = matches!(state, vmux_contract::session::RunState::Errored)
            && error
                .is_some_and(|error| vmux_contract::session::Failure(&error.0).needs_credentials());
        if !needs_credentials && !authentication.is_some_and(|authentication| authentication.active)
        {
            continue;
        }
        if matches!(state, vmux_contract::session::RunState::Errored) && queues.empty(current) {
            for message in transcripts.get(current).messages.iter().rev() {
                if let vmux_api::session::Message::User { text, .. } = message {
                    recoveries.write(vmux_contract::session::surface::RecoverPrompt {
                        session: session.clone(),
                        text: text.clone(),
                    });
                    break;
                }
            }
        }
        requests.write(ServiceRequest(ClientMessage::CloseAgentSession {
            sid: session.0.clone(),
        }));
        commands.trigger(UiEvent {
            page: saved.webview,
            payload: vmux_contract::session::event::ChatRetrySession,
        });
    }
}

fn finish_ui(
    mut finished: PopulatedMessageReader<KeySaveFinished>,
    managers: Query<(), With<SessionManagerView>>,
    views: SessionViews,
    sessions: Query<(&SessionId, &AgentId), With<Session>>,
    mut writer: UiStateWriter<KeyEntryUiState>,
) {
    for saved in finished.read() {
        let active_view = match &saved.session {
            None => managers.contains(saved.webview),
            Some(expected) => views
                .session(saved.webview)
                .and_then(|current| sessions.get(current).ok())
                .is_some_and(|(session, current_agent)| {
                    session == expected && *current_agent == saved.agent
                }),
        };
        if active_view {
            writer.push(
                saved.webview,
                KeyEntryUiState {
                    agent_id: saved.agent.0.clone(),
                    key_variable: AgentKey(&saved.agent.0).input_variable(),
                    pending: false,
                    failed: saved.failed,
                },
            );
        }
    }
}

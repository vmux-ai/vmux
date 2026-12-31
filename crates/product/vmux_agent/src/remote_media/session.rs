use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use tokio::sync::oneshot;
use vmux_api::protocol::{SharedFailure, SharedResponse};
use vmux_api::session::RemoteSession;
use vmux_contract::session::SessionId;
use vmux_ecs::{EntityTarget, OperationTarget, Uuid};

use super::files::Home;
use super::{
    Approve, Attach, Cancel, CollectPhase, HomeIo, InputIo, LookupIo, Media, MediaPhase, Prompt,
    PromptPhase, Sessions, SessionsIo, SubmitPhase,
};
use crate::acp::{AcpApproveTool, AcpCancelSession, AcpRemoteSession, ListAcpSessions};
use crate::remote::{Live, Response, Waiting};
use crate::service::runtime::AcpService;
use crate::service::task::{
    Accepted, Joined, JoinedResult, Loan, Output, RemoteBlockingTask, RemoteNativeTask,
};

pub(super) struct SessionPlugin;

impl Plugin for SessionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                collect_sessions,
                collect_lookup,
                collect_input,
                collect_home,
            )
                .chain()
                .in_set(CollectPhase::Session),
        )
        .add_systems(
            Update,
            (submit_simple, submit_home)
                .chain()
                .in_set(SubmitPhase::Session),
        );
    }
}

fn submit_simple(
    requests: Populated<
        (
            Entity,
            &EntityTarget<AcpService>,
            &Uuid,
            &Loan,
            Option<&SessionId>,
            Has<Sessions>,
            Has<Attach>,
            Has<Cancel>,
            Option<&Approve>,
            Option<&Media>,
        ),
        (Without<Waiting>, Without<Response>),
    >,
    services: Query<&AcpService>,
    mut commands: Commands,
) {
    for (entity, owner, uuid, loan, sid, sessions, attach, cancel, approve, media) in &requests {
        let Ok(service) = services.get(Entity::from(*owner)) else {
            continue;
        };
        let sessions_api = service.sessions.clone();
        let accepted = Accepted {
            owner: Entity::from(*owner),
            uuid: uuid.clone(),
        };
        if sessions {
            let native = commands
                .spawn((
                    RemoteNativeTask::from((loan, accepted, async move {
                        let (response, receiver) = oneshot::channel();
                        if sessions_api
                            .lists
                            .send(ListAcpSessions {
                                response: Some(response),
                            })
                            .is_err()
                        {
                            return Vec::new();
                        }
                        receiver.await.unwrap_or_default()
                    })),
                    OperationTarget::new(entity),
                ))
                .id();
            commands.entity(native).insert(SessionsIo);
            commands.entity(entity).insert(Waiting(native));
        } else if attach || media.is_some_and(|media| matches!(media.phase, MediaPhase::Lookup)) {
            let Some(sid) = sid else {
                continue;
            };
            let sid = sid.0.clone();
            let native = commands
                .spawn((
                    RemoteNativeTask::from((loan, accepted, async move {
                        AcpRemoteSession {
                            sessions: sessions_api,
                            sid,
                        }
                        .await
                    })),
                    OperationTarget::new(entity),
                ))
                .id();
            commands.entity(native).insert(LookupIo);
            commands.entity(entity).insert(Waiting(native));
        } else if cancel {
            let Some(sid) = sid else {
                continue;
            };
            let sid = sid.0.clone();
            let native = commands
                .spawn((
                    RemoteNativeTask::from((loan, accepted, async move {
                        AcpCancelSession {
                            sessions: sessions_api,
                            sid,
                        }
                        .await
                    })),
                    OperationTarget::new(entity),
                ))
                .id();
            commands.entity(native).insert(InputIo);
            commands.entity(entity).insert(Waiting(native));
        } else if let Some(approve) = approve {
            let Some(sid) = sid else {
                continue;
            };
            let sid = sid.0.clone();
            let call_id = approve.call_id.clone();
            let decision = approve.decision;
            let native = commands
                .spawn((
                    RemoteNativeTask::from((loan, accepted, async move {
                        AcpApproveTool {
                            sessions: sessions_api,
                            sid,
                            call_id,
                            decision,
                        }
                        .await
                    })),
                    OperationTarget::new(entity),
                ))
                .id();
            commands.entity(native).insert(InputIo);
            commands.entity(entity).insert(Waiting(native));
        }
    }
}

fn collect_sessions(
    mut tasks: Populated<
        (
            Entity,
            &mut Output<Vec<RemoteSession>>,
            &Joined,
            &Accepted,
            Option<&OperationTarget>,
        ),
        With<SessionsIo>,
    >,
    mut live: Live,
) {
    for (entity, mut output, joined, accepted, target) in &mut tasks {
        let result = JoinedResult::from((&mut *output, joined)).0;
        if let Some(target) = live.accepts(entity, accepted, target) {
            let response = match result {
                Ok(sessions) => SharedResponse::Sessions(sessions),
                Err(_) => SharedResponse::Failed(SharedFailure::Internal),
            };
            live.commands
                .entity(target)
                .remove::<Waiting>()
                .insert(Response(response));
        } else {
            live.fail_stale(entity, accepted, target);
        }
        live.commands.entity(entity).despawn();
    }
}

fn collect_lookup(
    mut tasks: Populated<
        (
            Entity,
            &mut Output<Option<RemoteSession>>,
            &Joined,
            &Accepted,
            Option<&OperationTarget>,
        ),
        With<LookupIo>,
    >,
    mut media: Query<&mut Media>,
    mut live: Live,
) {
    for (entity, mut output, joined, accepted, target) in &mut tasks {
        let found = matches!(JoinedResult::from((&mut *output, joined)).0, Ok(Some(_)));
        if let Some(target) = live.accepts(entity, accepted, target) {
            live.commands.entity(target).remove::<Waiting>();
            if !found {
                live.commands
                    .entity(target)
                    .insert(Response(SharedResponse::Failed(SharedFailure::NotFound)));
            } else if let Ok(mut media) = media.get_mut(target) {
                if media.query.len() > Media::MAX_MEDIA_QUERY_BYTES {
                    live.commands
                        .entity(target)
                        .insert(Response(SharedResponse::Failed(SharedFailure::Invalid)));
                } else {
                    media.phase = MediaPhase::Home;
                }
            } else {
                live.commands
                    .entity(target)
                    .insert(Response(SharedResponse::Ok));
            }
        } else {
            live.fail_stale(entity, accepted, target);
        }
        live.commands.entity(entity).despawn();
    }
}

fn collect_input(
    mut tasks: Populated<
        (
            Entity,
            &mut Output<bool>,
            &Joined,
            &Accepted,
            Option<&OperationTarget>,
        ),
        With<InputIo>,
    >,
    mut live: Live,
) {
    for (entity, mut output, joined, accepted, target) in &mut tasks {
        let response = match JoinedResult::from((&mut *output, joined)).0 {
            Ok(true) => SharedResponse::Ok,
            Ok(false) => SharedResponse::Failed(SharedFailure::NotFound),
            Err(_) => SharedResponse::Failed(SharedFailure::Internal),
        };
        if let Some(target) = live.accepts(entity, accepted, target) {
            live.commands
                .entity(target)
                .remove::<Waiting>()
                .insert(Response(response));
        } else {
            live.fail_stale(entity, accepted, target);
        }
        live.commands.entity(entity).despawn();
    }
}

fn submit_home(
    requests: Populated<
        (
            Entity,
            &EntityTarget<AcpService>,
            &Uuid,
            &Loan,
            Option<&Prompt>,
            Option<&Media>,
        ),
        (Without<Waiting>, Without<Response>),
    >,
    mut commands: Commands,
) {
    for (entity, owner, uuid, loan, prompt, media) in &requests {
        if !prompt.is_some_and(|prompt| matches!(prompt.phase, PromptPhase::Home))
            && !media.is_some_and(|media| matches!(media.phase, MediaPhase::Home))
        {
            continue;
        }
        let native = commands
            .spawn((
                RemoteBlockingTask::from((
                    loan,
                    Accepted {
                        owner: Entity::from(*owner),
                        uuid: uuid.clone(),
                    },
                    || Home::try_from(()),
                )),
                OperationTarget::new(entity),
            ))
            .id();
        commands.entity(native).insert(HomeIo);
        commands.entity(entity).insert(Waiting(native));
    }
}

fn collect_home(
    mut tasks: Populated<
        (
            Entity,
            &mut Output<Result<Home, String>>,
            &Joined,
            &Accepted,
            Option<&OperationTarget>,
        ),
        With<HomeIo>,
    >,
    mut prompts: Query<&mut Prompt>,
    mut media: Query<&mut Media>,
    mut live: Live,
) {
    for (entity, mut output, joined, accepted, target) in &mut tasks {
        let result = JoinedResult::from((&mut *output, joined)).0;
        if let Some(target) = live.accepts(entity, accepted, target) {
            live.commands.entity(target).remove::<Waiting>();
            if let Ok(Ok(home)) = result {
                live.commands.entity(target).insert(home);
                if let Ok(mut prompt) = prompts.get_mut(target) {
                    prompt.phase = PromptPhase::Files;
                }
                if let Ok(mut media) = media.get_mut(target) {
                    media.phase = MediaPhase::Candidate;
                }
            } else {
                let response = if prompts.contains(target) {
                    SharedResponse::Failed(SharedFailure::Invalid)
                } else {
                    SharedResponse::Media(Vec::new())
                };
                live.commands.entity(target).insert(Response(response));
            }
        } else {
            live.fail_stale(entity, accepted, target);
        }
        live.commands.entity(entity).despawn();
    }
}

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{SharedFailure, SharedResponse};
use vmux_ecs::{EntityTarget, OperationTarget, Uuid};
use vmux_session::SessionId;

use super::{
    Approve, Attach, Cancel, CollectPhase, HomeIo, InputIo, LookupIo, Media, MediaPhase, Prompt,
    PromptPhase, Sessions, SessionsIo, SubmitPhase,
};
use crate::driver::remote_file::Home;
use crate::driver::remote_task::{Accepted, Joined, Loan, Output};
use crate::driver::service::{AcpService, AcpServiceOps};
use crate::remote::{Live, Response, Waiting};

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
    requests: Query<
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
        let Ok(service) = services.get(vmux_ecs::EntityTargetOps(*owner).entity()) else {
            continue;
        };
        let sessions_api = AcpServiceOps(service).sessions().clone();
        let accepted = Accepted {
            owner: vmux_ecs::EntityTargetOps(*owner).entity(),
            uuid: uuid.clone(),
        };
        if sessions {
            let native = commands
                .spawn((
                    Output::spawn(loan, accepted, async move {
                        sessions_api.remote_sessions().await
                    }),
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
                    Output::spawn(loan, accepted, async move {
                        sessions_api.remote_session(sid).await
                    }),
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
                    Output::spawn(
                        loan,
                        accepted,
                        async move { sessions_api.cancel(sid).await },
                    ),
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
                    Output::spawn(loan, accepted, async move {
                        sessions_api.approve(sid, call_id, decision).await
                    }),
                    OperationTarget::new(entity),
                ))
                .id();
            commands.entity(native).insert(InputIo);
            commands.entity(entity).insert(Waiting(native));
        }
    }
}

fn collect_sessions(
    mut tasks: Query<
        (
            Entity,
            &mut Output<Vec<vmux_api::session::RemoteSession>>,
            &Joined,
            &Accepted,
            Option<&OperationTarget>,
        ),
        With<SessionsIo>,
    >,
    live: Live,
    mut commands: Commands,
) {
    for (entity, mut output, joined, accepted, target) in &mut tasks {
        let result = crate::driver::remote_task::OutputMut(&mut output).take(joined);
        if let Some(target) = live.accepts(entity, accepted, target) {
            let response = match result {
                Ok(sessions) => SharedResponse::Sessions(sessions),
                Err(_) => SharedResponse::Failed(SharedFailure::Internal),
            };
            commands
                .entity(target)
                .remove::<Waiting>()
                .insert(Response(response));
        } else if let Some(target) = live.matching(entity, accepted, target) {
            commands
                .entity(target)
                .remove::<Waiting>()
                .insert(Response(SharedResponse::Failed(SharedFailure::NoDesktop)));
        }
        commands.entity(entity).despawn();
    }
}

fn collect_lookup(
    mut tasks: Query<
        (
            Entity,
            &mut Output<Option<vmux_api::session::RemoteSession>>,
            &Joined,
            &Accepted,
            Option<&OperationTarget>,
        ),
        With<LookupIo>,
    >,
    mut media: Query<&mut Media>,
    live: Live,
    mut commands: Commands,
) {
    for (entity, mut output, joined, accepted, target) in &mut tasks {
        let found = matches!(
            crate::driver::remote_task::OutputMut(&mut output).take(joined),
            Ok(Some(_))
        );
        if let Some(target) = live.accepts(entity, accepted, target) {
            commands.entity(target).remove::<Waiting>();
            if !found {
                commands
                    .entity(target)
                    .insert(Response(SharedResponse::Failed(SharedFailure::NotFound)));
            } else if let Ok(mut media) = media.get_mut(target) {
                if media.query.len() > Media::MAX_MEDIA_QUERY_BYTES {
                    commands
                        .entity(target)
                        .insert(Response(SharedResponse::Failed(SharedFailure::Invalid)));
                } else {
                    media.phase = MediaPhase::Home;
                }
            } else {
                commands.entity(target).insert(Response(SharedResponse::Ok));
            }
        } else if let Some(target) = live.matching(entity, accepted, target) {
            commands
                .entity(target)
                .remove::<Waiting>()
                .insert(Response(SharedResponse::Failed(SharedFailure::NoDesktop)));
        }
        commands.entity(entity).despawn();
    }
}

fn collect_input(
    mut tasks: Query<
        (
            Entity,
            &mut Output<bool>,
            &Joined,
            &Accepted,
            Option<&OperationTarget>,
        ),
        With<InputIo>,
    >,
    live: Live,
    mut commands: Commands,
) {
    for (entity, mut output, joined, accepted, target) in &mut tasks {
        let response = match crate::driver::remote_task::OutputMut(&mut output).take(joined) {
            Ok(true) => SharedResponse::Ok,
            Ok(false) => SharedResponse::Failed(SharedFailure::NotFound),
            Err(_) => SharedResponse::Failed(SharedFailure::Internal),
        };
        if let Some(target) = live.accepts(entity, accepted, target) {
            commands
                .entity(target)
                .remove::<Waiting>()
                .insert(Response(response));
        } else if let Some(target) = live.matching(entity, accepted, target) {
            commands
                .entity(target)
                .remove::<Waiting>()
                .insert(Response(SharedResponse::Failed(SharedFailure::NoDesktop)));
        }
        commands.entity(entity).despawn();
    }
}

fn submit_home(
    requests: Query<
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
                Output::spawn_blocking(
                    loan,
                    Accepted {
                        owner: vmux_ecs::EntityTargetOps(*owner).entity(),
                        uuid: uuid.clone(),
                    },
                    Home::read,
                ),
                OperationTarget::new(entity),
            ))
            .id();
        commands.entity(native).insert(HomeIo);
        commands.entity(entity).insert(Waiting(native));
    }
}

fn collect_home(
    mut tasks: Query<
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
    live: Live,
    mut commands: Commands,
) {
    for (entity, mut output, joined, accepted, target) in &mut tasks {
        let result = crate::driver::remote_task::OutputMut(&mut output).take(joined);
        if let Some(target) = live.accepts(entity, accepted, target) {
            commands.entity(target).remove::<Waiting>();
            if let Ok(Ok(home)) = result {
                commands.entity(target).insert(home);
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
                commands.entity(target).insert(Response(response));
            }
        } else if let Some(target) = live.matching(entity, accepted, target) {
            commands
                .entity(target)
                .remove::<Waiting>()
                .insert(Response(SharedResponse::Failed(SharedFailure::NoDesktop)));
        }
        commands.entity(entity).despawn();
    }
}

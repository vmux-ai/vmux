use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::entity::Entity;
use bevy_ecs::hierarchy::ChildOf;
use bevy_ecs::message::MessageWriter;
use bevy_ecs::query::With;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::{Commands, Query, Res};
use vmux_api::session::SessionId;
use vmux_ecs::time::{Clock, Deadline, DeadlineOps, DeadlinePlugin};
use vmux_ecs::{Operation, OperationRetained, OperationState};
use vmux_session::host::Browsed;
use vmux_team::roster::Members;

use super::{
    MediaOfferDetails, MediaOfferGeneration, MediaOfferItem, MediaOfferPath, MediaQueryState,
    MediaReadOp, MountInterest, MountInterestKind, TeamPollState, TeamReadOp,
};
use crate::client::catalog::RemoteSessionItem;
use crate::client::connection::{
    ActiveConnectionHandle, AuthStage, ConnectionSource, MobileRoot, SourceEpoch,
    SourceUnauthorized,
};
use crate::client::io::{ReadMediaJob, ReadMediaReceipt, ReadTeamJob, ReadTeamReceipt};
use crate::client::session::{SelectedSession, SessionGeneration};
use crate::client::{DecideSet, MaterializeAdoptSet};
use crate::driver::remote::ApiError;

pub(super) struct TeamPoll;

pub(super) struct ActionsPollingPlugin;

impl BevyPlugin for ActionsPollingPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DeadlinePlugin::<TeamPoll>::default())
            .add_systems(
                PreUpdate,
                (adopt_media, adopt_team).in_set(MaterializeAdoptSet),
            )
            .add_systems(PreUpdate, (poll_media, poll_team).in_set(DecideSet));
    }
}

fn poll_media(
    mut roots: Query<
        (
            &SessionGeneration,
            Option<&SelectedSession>,
            &mut MediaQueryState,
        ),
        With<MobileRoot>,
    >,
    sessions: Query<&SessionId, With<RemoteSessionItem>>,
    sources: Query<(Entity, &SourceEpoch, &ActiveConnectionHandle), With<ConnectionSource>>,
    mut commands: Commands,
) {
    let Ok((generation, selected, mut media)) = roots.single_mut() else {
        return;
    };
    if !media.dirty || media.query.is_empty() {
        return;
    }
    let Some(selected) = selected else {
        return;
    };
    let Ok(session_id) = sessions.get(selected.0) else {
        return;
    };
    let Ok((source, epoch, active_handle)) = sources.single() else {
        return;
    };
    let Some(handle) = active_handle.0.clone() else {
        return;
    };
    media.dirty = false;
    commands.spawn((
        Operation::bundle("mobile.chat.media").unwrap().running(),
        OperationRetained,
        MediaReadOp {
            source,
            source_epoch: epoch.0,
            session_generation: generation.0,
            request_id: media.request_id,
            query: media.query.clone(),
        },
        ReadMediaJob {
            handle,
            sid: session_id.clone(),
            query: media.query.clone(),
        },
    ));
}

fn adopt_media(
    ops: Query<(Entity, &MediaReadOp, &ReadMediaReceipt)>,
    roots: Query<(Entity, &SessionGeneration, &MediaQueryState), With<MobileRoot>>,
    sources: Query<&SourceEpoch, With<ConnectionSource>>,
    existing_offers: Query<Entity, With<MediaOfferItem>>,
    mut browsed: MessageWriter<Browsed>,
    mut unauthorized: MessageWriter<SourceUnauthorized>,
    mut commands: Commands,
) {
    for (entity, op, receipt) in &ops {
        commands
            .entity(entity)
            .remove::<ReadMediaReceipt>()
            .remove::<MediaReadOp>()
            .remove::<OperationRetained>();
        let Ok((root, generation, media)) = roots.single() else {
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        };
        let valid_source = sources
            .single()
            .is_ok_and(|epoch| epoch.0 == op.source_epoch);
        let matches = valid_source
            && generation.0 == op.session_generation
            && media.request_id == op.request_id
            && media.query == op.query;
        if !matches {
            if valid_source && matches!(&receipt.0, Err(ApiError::Unauthorized)) {
                unauthorized.write(SourceUnauthorized {
                    source: op.source,
                    epoch: op.source_epoch,
                });
            }
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        }
        match &receipt.0 {
            Ok(entries) => {
                for offer in &existing_offers {
                    commands.entity(offer).despawn();
                }
                for entry in entries {
                    commands.spawn((
                        ChildOf(root),
                        MediaOfferItem,
                        MediaOfferGeneration(op.session_generation),
                        MediaOfferPath(entry.path.clone()),
                        MediaOfferDetails {
                            name: entry.name.clone(),
                            mime_type: entry.mime_type.clone(),
                            size: entry.size,
                            is_dir: entry.is_dir,
                            preview_data_url: entry.preview_data_url.clone(),
                        },
                    ));
                }
                browsed.write(Browsed {
                    request_id: op.request_id,
                    query: op.query.clone(),
                    entries: entries.clone(),
                });
                commands.entity(entity).insert(OperationState::Succeeded);
            }
            Err(ApiError::Unauthorized) => {
                unauthorized.write(SourceUnauthorized {
                    source: op.source,
                    epoch: op.source_epoch,
                });
                commands.entity(entity).insert(OperationState::Failed);
            }
            Err(_) => {
                commands.entity(entity).insert(OperationState::Failed);
            }
        }
    }
}

fn poll_team(
    mut roots: Query<(&mut TeamPollState, Option<&Deadline<TeamPoll>>), With<MobileRoot>>,
    sources: Query<
        (Entity, &AuthStage, &SourceEpoch, &ActiveConnectionHandle),
        With<ConnectionSource>,
    >,
    interests: Query<&MountInterest>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let has_team_interest = interests
        .iter()
        .any(|interest| interest.kind == MountInterestKind::Team);
    if !has_team_interest {
        return;
    }
    let Ok((mut poll, deadline)) = roots.single_mut() else {
        return;
    };
    if deadline.is_some_and(|deadline| !DeadlineOps(deadline).is_due(&clock)) {
        return;
    }
    let Ok((source, auth, epoch, active_handle)) = sources.single() else {
        return;
    };
    if *auth != AuthStage::Paired
        || poll.in_flight_epoch == Some(epoch.0)
        || poll.stopped_for_epoch == Some(epoch.0)
    {
        return;
    }
    let Some(handle) = active_handle.0.clone() else {
        return;
    };
    poll.in_flight_epoch = Some(epoch.0);
    commands.spawn((
        Operation::bundle("mobile.team.read").unwrap().running(),
        OperationRetained,
        TeamReadOp {
            source,
            source_epoch: epoch.0,
        },
        ReadTeamJob { handle },
    ));
}

#[allow(clippy::too_many_arguments)]
fn adopt_team(
    ops: Query<(Entity, &TeamReadOp, &ReadTeamReceipt)>,
    mut roots: Query<(Entity, &mut TeamPollState), With<MobileRoot>>,
    sources: Query<&SourceEpoch, With<ConnectionSource>>,
    interests: Query<&MountInterest>,
    clock: Res<Clock>,
    mut members_writer: MessageWriter<Members>,
    mut unauthorized: MessageWriter<SourceUnauthorized>,
    mut commands: Commands,
) {
    let has_team_interest = interests
        .iter()
        .any(|interest| interest.kind == MountInterestKind::Team);
    for (entity, op, receipt) in &ops {
        commands
            .entity(entity)
            .remove::<ReadTeamReceipt>()
            .remove::<TeamReadOp>()
            .remove::<OperationRetained>();
        let Ok((root_entity, mut poll)) = roots.single_mut() else {
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        };
        let valid_source = sources
            .get(op.source)
            .is_ok_and(|epoch| epoch.0 == op.source_epoch);
        if poll.in_flight_epoch == Some(op.source_epoch) {
            poll.in_flight_epoch = None;
        }
        if !valid_source {
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        }
        commands
            .entity(root_entity)
            .insert(Deadline::<TeamPoll>::at(
                vmux_ecs::time::ClockOps(&clock).deadline(TeamPollState::POLL_INTERVAL),
            ));
        match &receipt.0 {
            Ok(members) => {
                if has_team_interest {
                    members_writer.write(Members(members.clone()));
                }
                commands.entity(entity).insert(OperationState::Succeeded);
            }
            Err(ApiError::Unauthorized) => {
                poll.stopped_for_epoch = Some(op.source_epoch);
                unauthorized.write(SourceUnauthorized {
                    source: op.source,
                    epoch: op.source_epoch,
                });
                commands.entity(entity).insert(OperationState::Failed);
            }
            Err(ApiError::NotFound) => {
                poll.stopped_for_epoch = Some(op.source_epoch);
                commands.entity(entity).insert(OperationState::Failed);
            }
            Err(ApiError::Message(_)) => {
                commands.entity(entity).insert(OperationState::Failed);
            }
        }
    }
}

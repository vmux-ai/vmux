use std::time::Duration;

use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::hierarchy::ChildOf;
use bevy_ecs::message::{Message, MessageReader};
use bevy_ecs::query::With;
use bevy_ecs::schedule::{IntoScheduleConfigs, SystemSet};
use bevy_ecs::system::{Commands, Query};
use vmux_api::protocol::ApprovalDecision;
use vmux_ecs::time::Deadline;

use crate::client::connection::{MobileRoot, SourceInvalidated};
use crate::client::runtime::MountId;
use crate::client::session::{SelectedSession, SessionGeneration, SessionInvalidateSet};
use crate::client::{AdmitSet, InvalidateSet};
use composer::ActionsComposerPlugin;
use polling::ActionsPollingPlugin;
use receipts::ActionsReceiptsPlugin;

mod composer;
mod polling;
mod receipts;

pub(crate) struct MobileActionsPlugin;

impl BevyPlugin for MobileActionsPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<SubmitPromptIntent>()
            .add_message::<ChangeDraftIntent>()
            .add_message::<RemoveAttachmentIntent>()
            .add_message::<CancelChatIntent>()
            .add_message::<EscapeChatIntent>()
            .add_message::<ApproveCallIntent>()
            .add_message::<SelectModelIntent>()
            .add_message::<SetEffortIntent>()
            .add_message::<AttachPathsIntent>()
            .add_message::<MountInterestAdded>()
            .add_message::<MountRetired>()
            .configure_sets(
                PreUpdate,
                (ActionsAdmitPhase::Mounts, ActionsAdmitPhase::Composer)
                    .chain()
                    .in_set(AdmitSet),
            )
            .add_systems(PreUpdate, track_mounts.in_set(ActionsAdmitPhase::Mounts))
            .add_systems(
                PreUpdate,
                reset_for_session
                    .in_set(InvalidateSet)
                    .after(SessionInvalidateSet),
            )
            .add_plugins((
                ActionsComposerPlugin,
                ActionsReceiptsPlugin,
                ActionsPollingPlugin,
            ));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ActionsAdmitPhase {
    Mounts,
    Composer,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MountInterestKind {
    Chat,
    Team,
}

#[derive(Component, Clone, Copy, Debug, Eq, PartialEq)]
struct MountInterest {
    mount: MountId,
    kind: MountInterestKind,
}

#[derive(Message)]
pub(crate) struct MountInterestAdded {
    pub(crate) mount: MountId,
    pub(crate) kind: MountInterestKind,
}

#[derive(Message)]
pub(crate) struct MountRetired(pub(crate) MountId);

#[derive(Message)]
pub(crate) struct SubmitPromptIntent {
    pub(crate) text: String,
}

#[derive(Message)]
pub(crate) struct ChangeDraftIntent {
    pub(crate) text: String,
}

#[derive(Message)]
pub(crate) struct RemoveAttachmentIntent {
    pub(crate) path: String,
}

#[derive(Message)]
pub(crate) struct CancelChatIntent;

#[derive(Message)]
pub(crate) struct EscapeChatIntent;

#[derive(Message)]
pub(crate) struct ApproveCallIntent {
    pub(crate) call_id: String,
    pub(crate) decision: ApprovalDecision,
}

#[derive(Message)]
pub(crate) struct SelectModelIntent {
    pub(crate) model_id: String,
}

#[derive(Message)]
pub(crate) struct SetEffortIntent {
    pub(crate) level: String,
}

#[derive(Message)]
pub(crate) struct AttachPathsIntent {
    pub(crate) paths: Vec<String>,
}

#[derive(Component, Default)]
pub(crate) struct ComposerDraft(pub(crate) String);

#[derive(Component, Default)]
pub(crate) struct ComposerEffectRevision(pub(crate) u64);

#[derive(Component, Default)]
pub(crate) struct MediaQueryState {
    pub(crate) request_id: u64,
    pub(crate) query: String,
    pub(crate) session_generation: u64,
    pub(crate) dirty: bool,
}

#[derive(Component)]
pub(crate) struct ModelPollState {
    pub(crate) session_generation: u64,
    pub(crate) attempts_remaining: u8,
    pub(crate) in_flight: bool,
    pub(crate) completed: bool,
}

impl ModelPollState {
    const FETCH_ATTEMPTS: u8 = 5;
    const RETRY_INTERVAL: Duration = Duration::from_secs(1);
}

impl Default for ModelPollState {
    fn default() -> Self {
        Self {
            session_generation: 0,
            attempts_remaining: Self::FETCH_ATTEMPTS,
            in_flight: false,
            completed: false,
        }
    }
}

#[derive(Component, Default)]
pub(crate) struct TeamPollState {
    pub(crate) in_flight_epoch: Option<u64>,
    pub(crate) stopped_for_epoch: Option<u64>,
}

impl TeamPollState {
    const POLL_INTERVAL: Duration = Duration::from_secs(3);
}

#[derive(Component)]
struct MediaOfferItem;

#[derive(Component)]
struct MediaOfferGeneration(u64);

#[derive(Component)]
struct MediaOfferPath(String);

#[derive(Component)]
struct MediaOfferDetails {
    name: String,
    mime_type: String,
    size: u64,
    is_dir: bool,
    preview_data_url: String,
}

#[derive(Component)]
struct PromptSendOp {
    source: Entity,
    source_epoch: u64,
    session_generation: u64,
}

#[derive(Component)]
struct ScopedActionOp {
    source: Entity,
    source_epoch: u64,
}

#[derive(Component)]
struct ModelsReadOp {
    source: Entity,
    source_epoch: u64,
    session_generation: u64,
}

#[derive(Component)]
struct MediaReadOp {
    source: Entity,
    source_epoch: u64,
    session_generation: u64,
    request_id: u64,
    query: String,
}

#[derive(Component)]
struct TeamReadOp {
    source: Entity,
    source_epoch: u64,
}

fn track_mounts(
    mut added: MessageReader<MountInterestAdded>,
    mut retired: MessageReader<MountRetired>,
    roots: Query<Entity, With<MobileRoot>>,
    interests: Query<(Entity, &MountInterest)>,
    mut commands: Commands,
) {
    let Ok(root) = roots.single() else {
        return;
    };
    let mut removed_mounts = Vec::new();
    for MountRetired(mount) in retired.read() {
        removed_mounts.push(*mount);
    }
    if !removed_mounts.is_empty() {
        for (entity, interest) in &interests {
            if removed_mounts.contains(&interest.mount) {
                commands.entity(entity).despawn();
            }
        }
    }
    for event in added.read() {
        if removed_mounts.contains(&event.mount) {
            continue;
        }
        let exists = interests
            .iter()
            .any(|(_, interest)| interest.mount == event.mount && interest.kind == event.kind);
        if !exists {
            commands.spawn((
                ChildOf(root),
                MountInterest {
                    mount: event.mount,
                    kind: event.kind,
                },
            ));
        }
    }
}

#[allow(clippy::type_complexity)]
fn reset_for_session(
    mut invalidated: MessageReader<SourceInvalidated>,
    mut roots: Query<
        (
            Entity,
            &SessionGeneration,
            Option<&SelectedSession>,
            &mut ComposerDraft,
            &mut MediaQueryState,
            &mut ModelPollState,
            &mut TeamPollState,
        ),
        With<MobileRoot>,
    >,
    offers: Query<(Entity, &MediaOfferGeneration), With<MediaOfferItem>>,
    mut commands: Commands,
) {
    let source_reset = invalidated.read().count() > 0;
    let Ok((
        root_entity,
        generation,
        selected,
        mut draft,
        mut media,
        mut model_poll,
        mut team_poll,
    )) = roots.single_mut()
    else {
        return;
    };
    if source_reset {
        team_poll.in_flight_epoch = None;
        team_poll.stopped_for_epoch = None;
        commands
            .entity(root_entity)
            .remove::<Deadline<polling::TeamPoll>>();
    }
    if model_poll.session_generation != generation.0 {
        model_poll.session_generation = generation.0;
        model_poll.attempts_remaining = ModelPollState::FETCH_ATTEMPTS;
        model_poll.in_flight = false;
        model_poll.completed = false;
        commands
            .entity(root_entity)
            .remove::<Deadline<receipts::ModelPoll>>();
    }
    if media.session_generation != generation.0 {
        media.session_generation = generation.0;
        media.query.clear();
        media.dirty = false;
        if selected.is_none() {
            draft.0.clear();
        }
        for (entity, offer_gen) in &offers {
            if offer_gen.0 != generation.0 {
                commands.entity(entity).despawn();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::RemoteClientDomainPlugin;
    use crate::client::catalog::{ReconcileSessions, RemoteSessionItem};
    use crate::client::connection::{
        ActiveConnectionHandle, AuthStage, ConnectionSource, DisconnectRequest, SourceEpoch,
    };
    use crate::client::io::{ConnectionHandle, ReadTeamJob, ReadTeamReceipt};
    use crate::client::runtime::RuntimeHandle;
    use crate::client::session::{LeaveSession, MobileRoute, OpenSession};
    use bevy_window::AppLifecycle;
    use vmux_api::session::{RemoteSession, RemoteStatus, SessionId};
    use vmux_ecs::time::Clock;
    use vmux_session::host::{
        Agents, Attach, Attachments, Browsed, ChatRuntime, Conversation, LiveTurn, Log, Models,
        PublishComposerEffect, RemoveAttachment, Reported, RepublishChatUiState, Submitted,
    };

    fn paired_runtime() -> RuntimeHandle {
        vmux_ui::i18n::Locale::from("en-US").make_current();
        let mut app = App::new();
        app.insert_resource(Clock::fake(1_000))
            .add_message::<Reported>()
            .add_message::<Submitted>()
            .add_message::<Agents>()
            .add_message::<Models>()
            .add_message::<Browsed>()
            .add_message::<Attach>()
            .add_message::<RemoveAttachment>()
            .add_message::<PublishComposerEffect>()
            .add_message::<RepublishChatUiState>()
            .add_plugins((
                vmux_start::roster::RosterPlugin,
                vmux_team::roster::RosterPlugin,
                RemoteClientDomainPlugin,
            ));
        app.world_mut().spawn((
            ChatRuntime,
            Conversation::default(),
            Log::default(),
            LiveTurn::default(),
            Attachments::default(),
            Models::default(),
            Browsed::default(),
        ));
        let runtime = RuntimeHandle::from_app(app);
        runtime.report_lifecycle(AppLifecycle::Running);
        runtime.update();
        runtime.with_world_mut(|world| {
            let mut query = world.query_filtered::<
                (Entity, &mut AuthStage, &mut ActiveConnectionHandle),
                With<ConnectionSource>,
            >();
            let (source, mut auth, mut handle) = query.single_mut(world).unwrap();
            *auth = AuthStage::Paired;
            handle.0 = Some(ConnectionHandle::fake(1));
            world.write_message(ReconcileSessions {
                source,
                epoch: 1,
                sessions: vec![RemoteSession {
                    id: SessionId::from("s1"),
                    url: "vmux://s1".to_string(),
                    title: "Session 1".to_string(),
                    name: "s1".to_string(),
                    runtime: "claude".to_string(),
                    model: None,
                    cwd: "/tmp".to_string(),
                    status: RemoteStatus::Idle,
                    approval: None,
                    created_at_ms: 1,
                }],
            });
        });
        runtime.update();
        runtime
    }

    #[test]
    fn leave_session_clears_composer_draft_in_same_frame() {
        let runtime = paired_runtime();
        runtime.send(OpenSession(SessionId::from("s1")));
        runtime.update();
        runtime.send(ChangeDraftIntent {
            text: "secret draft".to_string(),
        });
        runtime.update();
        assert_eq!(
            runtime.with_world_mut(|world| {
                world
                    .query_filtered::<&ComposerDraft, With<MobileRoot>>()
                    .single(world)
                    .unwrap()
                    .0
                    .clone()
            }),
            "secret draft"
        );

        runtime.send(LeaveSession);
        runtime.update();

        let (draft, selected) = runtime.with_world_mut(|world| {
            let (draft, selected) = world
                .query_filtered::<(&ComposerDraft, Option<&SelectedSession>), With<MobileRoot>>()
                .single(world)
                .unwrap();
            (draft.0.clone(), selected.cloned())
        });
        assert!(selected.is_none());
        assert!(draft.is_empty());
    }

    #[test]
    fn disconnect_clears_session_draft_and_catalog_in_same_frame() {
        let runtime = paired_runtime();
        runtime.send(OpenSession(SessionId::from("s1")));
        runtime.update();
        runtime.send(ChangeDraftIntent {
            text: "unsent".to_string(),
        });
        runtime.update();

        runtime.send(DisconnectRequest);
        runtime.update();

        let (auth, route, selected, draft, catalog_count) = runtime.with_world_mut(|world| {
            let auth = *world
                .query_filtered::<&AuthStage, With<ConnectionSource>>()
                .single(world)
                .unwrap();
            let (route, selected, draft) = {
                let (route, selected, draft) = world
                    .query_filtered::<(&MobileRoute, Option<&SelectedSession>, &ComposerDraft), With<MobileRoot>>()
                    .single(world)
                    .unwrap();
                (*route, selected.is_some(), draft.0.clone())
            };
            let catalog_count = world
                .query_filtered::<Entity, With<RemoteSessionItem>>()
                .iter(world)
                .count();
            (auth, route, selected, draft, catalog_count)
        });
        assert_eq!(auth, AuthStage::Unpaired);
        assert_eq!(route, MobileRoute::Start);
        assert!(!selected);
        assert!(draft.is_empty());
        assert_eq!(catalog_count, 0);
    }

    #[test]
    fn team_poll_resets_on_invalidation_and_ignores_stale_epoch_receipt() {
        let runtime = paired_runtime();
        let mount = runtime.allocate_mount();
        runtime.send(MountInterestAdded {
            mount,
            kind: MountInterestKind::Team,
        });
        runtime.update();

        let first_job = runtime.with_world_mut(|world| {
            world
                .query_filtered::<Entity, With<ReadTeamJob>>()
                .single(world)
                .unwrap()
        });

        runtime.with_world_mut(|world| {
            let mut query = world.query_filtered::<(
                Entity,
                &mut SourceEpoch,
                &mut AuthStage,
                &mut ActiveConnectionHandle,
            ), With<ConnectionSource>>();
            let (source, mut epoch, mut auth, mut handle) = query.single_mut(world).unwrap();
            epoch.0 = 2;
            *auth = AuthStage::Paired;
            handle.0 = Some(ConnectionHandle::fake(2));
            world.write_message(SourceInvalidated { source });
        });
        runtime.update();

        let jobs_after_epoch2 = runtime.with_world_mut(|world| {
            world
                .query_filtered::<(Entity, &TeamReadOp), With<ReadTeamJob>>()
                .iter(world)
                .map(|(entity, op)| (entity, op.source_epoch))
                .collect::<Vec<_>>()
        });
        assert!(jobs_after_epoch2.iter().any(|(_, epoch)| *epoch == 2));

        runtime.with_world_mut(|world| {
            world
                .entity_mut(first_job)
                .remove::<ReadTeamJob>()
                .insert(ReadTeamReceipt(Ok(Vec::new())));
        });
        runtime.update();

        let in_flight = runtime.with_world_mut(|world| {
            world
                .query_filtered::<&TeamPollState, With<MobileRoot>>()
                .single(world)
                .unwrap()
                .in_flight_epoch
        });
        assert_eq!(in_flight, Some(2));
    }
}

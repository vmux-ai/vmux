use std::time::{Duration, Instant};

use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::hierarchy::ChildOf;
use bevy_ecs::message::{Message, MessageReader};
use bevy_ecs::query::With;
use bevy_ecs::schedule::{IntoScheduleConfigs, SystemSet};
use bevy_ecs::system::{Commands, Query};
use vmux_api::protocol::ApprovalDecision;
use vmux_session::event::ChatComposerEffect;

use crate::client::connection::{MobileRoot, SourceInvalidated};
use crate::client::runtime::MountId;
use crate::client::session::{SelectedSession, SessionGeneration};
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
            .add_systems(PreUpdate, reset_for_session.in_set(InvalidateSet))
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

impl ComposerEffectRevision {
    fn clear_effect(&mut self, draft: &mut ComposerDraft) -> Option<ChatComposerEffect> {
        if draft.0.is_empty() {
            return None;
        }
        self.0 = self.0.wrapping_add(1).max(1);
        draft.0.clear();
        Some(ChatComposerEffect {
            revision: self.0,
            draft: String::new(),
            focus: true,
        })
    }
}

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
    pub(crate) next_at: Instant,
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
            next_at: Instant::now(),
            in_flight: false,
            completed: false,
        }
    }
}

#[derive(Component)]
pub(crate) struct TeamPollState {
    pub(crate) next_at: Instant,
    pub(crate) in_flight: bool,
    pub(crate) stopped_for_epoch: Option<u64>,
}

impl TeamPollState {
    const POLL_INTERVAL: Duration = Duration::from_secs(3);
}

impl Default for TeamPollState {
    fn default() -> Self {
        Self {
            next_at: Instant::now(),
            in_flight: false,
            stopped_for_epoch: None,
        }
    }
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
    source_epoch: u64,
    session_generation: u64,
}

#[derive(Component)]
struct ScopedActionOp;

#[derive(Component)]
struct ModelsReadOp {
    source: Entity,
    source_epoch: u64,
    session_generation: u64,
}

#[derive(Component)]
struct MediaReadOp {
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
    let Ok((generation, selected, mut draft, mut media, mut model_poll, mut team_poll)) =
        roots.single_mut()
    else {
        return;
    };
    if source_reset {
        team_poll.stopped_for_epoch = None;
        team_poll.next_at = Instant::now();
    }
    if model_poll.session_generation != generation.0 {
        model_poll.session_generation = generation.0;
        model_poll.attempts_remaining = ModelPollState::FETCH_ATTEMPTS;
        model_poll.next_at = Instant::now();
        model_poll.in_flight = false;
        model_poll.completed = false;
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

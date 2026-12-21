use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::entity::Entity;
use bevy_ecs::message::{MessageReader, MessageWriter};
use bevy_ecs::query::With;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::{Commands, Query};
use vmux_api::prompt_media::{ChatAttachment, InlineMediaQuery};
use vmux_api::session::{AgentAttachment, RemoteEvent, RemoteStatus, SessionId};
use vmux_ecs::{Operation, OperationRetained};
use vmux_session::host::{
    Attach, Attachments, Browsed, ChatRuntime, Conversation, PublishComposerEffect,
    RemoveAttachment, Reported, Submitted,
};

use super::{
    ActionsAdmitPhase, ApproveCallIntent, AttachPathsIntent, CancelChatIntent, ChangeDraftIntent,
    ComposerDraft, ComposerEffectRevision, EscapeChatIntent, MediaOfferDetails,
    MediaOfferGeneration, MediaOfferItem, MediaOfferPath, MediaQueryState, PromptSendOp,
    RemoveAttachmentIntent, ScopedActionOp, SelectModelIntent, SetEffortIntent, SubmitPromptIntent,
};
use crate::client::catalog::RemoteSessionItem;
use crate::client::connection::{
    ActiveConnectionHandle, ClientOperationSequence, ConnectionSource, MobileRoot, SourceEpoch,
};
use crate::client::io::{
    ApproveCallJob, CancelChatJob, SelectRemoteModelJob, SendPromptJob, SetRemoteEffortJob,
};
use crate::client::session::{SelectedSession, SessionGeneration};

pub(super) struct ActionsComposerPlugin;

impl BevyPlugin for ActionsComposerPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PreUpdate,
            (
                admit_draft,
                admit_attach,
                admit_remove_attachment,
                admit_submit,
                admit_cancel,
                admit_escape,
                admit_approve,
                admit_select_model,
                admit_set_effort,
            )
                .chain()
                .in_set(ActionsAdmitPhase::Composer),
        );
    }
}

fn admit_draft(
    mut intents: MessageReader<ChangeDraftIntent>,
    mut roots: Query<
        (&SessionGeneration, &mut ComposerDraft, &mut MediaQueryState),
        With<MobileRoot>,
    >,
    offers: Query<Entity, With<MediaOfferItem>>,
    mut browsed: MessageWriter<Browsed>,
    mut commands: Commands,
) {
    let Ok((generation, mut draft, mut media)) = roots.single_mut() else {
        return;
    };
    for intent in intents.read() {
        draft.0.clone_from(&intent.text);
        let query = InlineMediaQuery::parse(&intent.text)
            .map(|parsed| parsed.query.to_string())
            .unwrap_or_default();
        if media.query == query && media.session_generation == generation.0 && media.request_id > 0
        {
            continue;
        }
        media.request_id = media.request_id.wrapping_add(1).max(1);
        media.query = query.clone();
        media.session_generation = generation.0;
        if query.is_empty() {
            media.dirty = false;
            for entity in &offers {
                commands.entity(entity).despawn();
            }
            browsed.write(Browsed {
                request_id: media.request_id,
                query,
                entries: Vec::new(),
            });
        } else {
            media.dirty = true;
        }
    }
}

fn admit_attach(
    mut intents: MessageReader<AttachPathsIntent>,
    roots: Query<&SessionGeneration, With<MobileRoot>>,
    offers: Query<
        (&MediaOfferGeneration, &MediaOfferPath, &MediaOfferDetails),
        With<MediaOfferItem>,
    >,
    mut attach: MessageWriter<Attach>,
) {
    let Ok(generation) = roots.single() else {
        return;
    };
    for intent in intents.read() {
        let mut resolved = Vec::with_capacity(intent.paths.len());
        for path in &intent.paths {
            for (offer_gen, offer_path, details) in &offers {
                if offer_gen.0 != generation.0 || &offer_path.0 != path || details.is_dir {
                    continue;
                }
                resolved.push(ChatAttachment {
                    path: offer_path.0.clone(),
                    name: details.name.clone(),
                    mime_type: details.mime_type.clone(),
                    size: details.size,
                    preview_data_url: details.preview_data_url.clone(),
                    media_url: String::new(),
                });
                break;
            }
        }
        attach.write(Attach(resolved));
    }
}

fn admit_remove_attachment(
    mut intents: MessageReader<RemoveAttachmentIntent>,
    mut remove: MessageWriter<RemoveAttachment>,
) {
    for intent in intents.read() {
        remove.write(RemoveAttachment(intent.path.clone()));
    }
}

type SubmitRootQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static SessionGeneration,
        Option<&'static SelectedSession>,
        &'static mut ClientOperationSequence,
        &'static mut ComposerDraft,
        &'static mut ComposerEffectRevision,
    ),
    With<MobileRoot>,
>;

#[allow(clippy::too_many_arguments)]
fn admit_submit(
    mut intents: MessageReader<SubmitPromptIntent>,
    mut roots: SubmitRootQuery,
    sessions: Query<&SessionId, With<RemoteSessionItem>>,
    sources: Query<(Entity, &SourceEpoch, &ActiveConnectionHandle), With<ConnectionSource>>,
    attachments_query: Query<&Attachments, With<ChatRuntime>>,
    mut submitted: MessageWriter<Submitted>,
    mut effects: MessageWriter<PublishComposerEffect>,
    mut commands: Commands,
) {
    let Ok((generation, selected, mut sequence, mut draft, mut revision)) = roots.single_mut()
    else {
        return;
    };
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
    for intent in intents.read() {
        let attachments = attachments_query
            .single()
            .map(|selected_attachments| {
                selected_attachments
                    .0
                    .iter()
                    .map(AgentAttachment::from)
                    .collect()
            })
            .unwrap_or_default();
        if !draft.0.is_empty() {
            revision.0 = revision.0.wrapping_add(1).max(1);
            draft.0.clear();
            effects.write(PublishComposerEffect(
                vmux_session::event::ChatComposerEffect {
                    revision: revision.0,
                    draft: String::new(),
                    focus: true,
                },
            ));
        }
        submitted.write(Submitted);
        commands.spawn((
            Operation::bundle("mobile.chat.submit").unwrap().running(),
            OperationRetained,
            PromptSendOp {
                source,
                source_epoch: epoch.0,
                session_generation: generation.0,
            },
            SendPromptJob {
                handle: handle.clone(),
                sid: session_id.clone(),
                client_op_id: crate::client::connection::ConnectionOps::next_op_id(&mut sequence),
                text: intent.text.clone(),
                attachments,
            },
        ));
    }
}

fn admit_cancel(
    mut intents: MessageReader<CancelChatIntent>,
    roots: Query<Option<&SelectedSession>, With<MobileRoot>>,
    sessions: Query<&SessionId, With<RemoteSessionItem>>,
    sources: Query<(Entity, &SourceEpoch, &ActiveConnectionHandle), With<ConnectionSource>>,
    mut commands: Commands,
) {
    if intents.read().count() == 0 {
        return;
    }
    let Ok(Some(selected)) = roots.single() else {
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
    commands.spawn((
        Operation::bundle("mobile.chat.cancel").unwrap().running(),
        OperationRetained,
        ScopedActionOp {
            source,
            source_epoch: epoch.0,
        },
        CancelChatJob {
            handle,
            sid: session_id.clone(),
        },
    ));
}

fn admit_escape(
    mut intents: MessageReader<EscapeChatIntent>,
    mut roots: Query<
        (
            Option<&SelectedSession>,
            &mut ComposerDraft,
            &mut ComposerEffectRevision,
        ),
        With<MobileRoot>,
    >,
    sessions: Query<&SessionId, With<RemoteSessionItem>>,
    sources: Query<(Entity, &SourceEpoch, &ActiveConnectionHandle), With<ConnectionSource>>,
    chats: Query<&Conversation, With<ChatRuntime>>,
    mut effects: MessageWriter<PublishComposerEffect>,
    mut commands: Commands,
) {
    if intents.read().count() == 0 {
        return;
    }
    let Ok((selected, mut draft, mut revision)) = roots.single_mut() else {
        return;
    };
    let Some(selected) = selected else {
        return;
    };
    let Ok(session_id) = sessions.get(selected.0) else {
        return;
    };
    let running = chats
        .single()
        .is_ok_and(|conversation| matches!(conversation.status, RemoteStatus::Streaming));
    if !running && !draft.0.is_empty() {
        revision.0 = revision.0.wrapping_add(1).max(1);
        draft.0.clear();
        effects.write(PublishComposerEffect(
            vmux_session::event::ChatComposerEffect {
                revision: revision.0,
                draft: String::new(),
                focus: true,
            },
        ));
    }
    let Ok((source, epoch, active_handle)) = sources.single() else {
        return;
    };
    let Some(handle) = active_handle.0.clone() else {
        return;
    };
    commands.spawn((
        Operation::bundle("mobile.chat.cancel").unwrap().running(),
        OperationRetained,
        ScopedActionOp {
            source,
            source_epoch: epoch.0,
        },
        CancelChatJob {
            handle,
            sid: session_id.clone(),
        },
    ));
}

fn admit_approve(
    mut intents: MessageReader<ApproveCallIntent>,
    roots: Query<Option<&SelectedSession>, With<MobileRoot>>,
    sessions: Query<&SessionId, With<RemoteSessionItem>>,
    sources: Query<(Entity, &SourceEpoch, &ActiveConnectionHandle), With<ConnectionSource>>,
    mut reported: MessageWriter<Reported>,
    mut commands: Commands,
) {
    let Ok(Some(selected)) = roots.single() else {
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
    for intent in intents.read() {
        reported.write(Reported(RemoteEvent::Approval { approval: None }));
        commands.spawn((
            Operation::bundle("mobile.chat.approve").unwrap().running(),
            OperationRetained,
            ScopedActionOp {
                source,
                source_epoch: epoch.0,
            },
            ApproveCallJob {
                handle: handle.clone(),
                sid: session_id.clone(),
                call_id: intent.call_id.clone(),
                decision: intent.decision,
            },
        ));
    }
}

fn admit_select_model(
    mut intents: MessageReader<SelectModelIntent>,
    roots: Query<Option<&SelectedSession>, With<MobileRoot>>,
    sessions: Query<&SessionId, With<RemoteSessionItem>>,
    sources: Query<(Entity, &SourceEpoch, &ActiveConnectionHandle), With<ConnectionSource>>,
    mut commands: Commands,
) {
    let Ok(Some(selected)) = roots.single() else {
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
    for intent in intents.read() {
        commands.spawn((
            Operation::bundle("mobile.chat.select_model")
                .unwrap()
                .running(),
            OperationRetained,
            ScopedActionOp {
                source,
                source_epoch: epoch.0,
            },
            SelectRemoteModelJob {
                handle: handle.clone(),
                sid: session_id.clone(),
                model_id: intent.model_id.clone(),
            },
        ));
    }
}

fn admit_set_effort(
    mut intents: MessageReader<SetEffortIntent>,
    roots: Query<Option<&SelectedSession>, With<MobileRoot>>,
    sessions: Query<&SessionId, With<RemoteSessionItem>>,
    sources: Query<(Entity, &SourceEpoch, &ActiveConnectionHandle), With<ConnectionSource>>,
    mut commands: Commands,
) {
    let Ok(Some(selected)) = roots.single() else {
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
    for intent in intents.read() {
        commands.spawn((
            Operation::bundle("mobile.chat.set_effort")
                .unwrap()
                .running(),
            OperationRetained,
            ScopedActionOp {
                source,
                source_epoch: epoch.0,
            },
            SetRemoteEffortJob {
                handle: handle.clone(),
                sid: session_id.clone(),
                level: intent.level.clone(),
            },
        ));
    }
}

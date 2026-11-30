use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_api::prompt_media::{ChatAttachments, ChatMediaEntry};

use super::conversation::Submitted;
use super::state::{ChatRuntime, ChatUiStateProjection, RepublishChatUiState};
use crate::event::{ChatMediaState, ChatPromptFocusEffect};

#[cfg(host)]
pub(crate) use input::ChatPromptInputPlugin;
pub use state::{Attach, Attachments, Browsed, Media, RemoveAttachment};
pub(crate) use state::{AttachmentPreviews, ChatPromptFocusRevision};

#[cfg(host)]
mod input;
mod state;
#[cfg(test)]
mod tests;

pub struct ChatPromptPlugin;

impl Plugin for ChatPromptPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<Attach>()
            .add_message::<RemoveAttachment>()
            .add_message::<Submitted>()
            .add_message::<Browsed>()
            .add_systems(
                Update,
                (
                    (fold_attachments, remove_attachments, spend_attachments)
                        .chain()
                        .in_set(PromptProjection),
                    receive_browsed.before(project_media),
                    project_media.in_set(PromptProjection),
                    emit_attachments.after(PromptProjection),
                    emit_media.after(PromptProjection),
                ),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct PromptProjection;

type ChangedMediaPicker<'w, 's> =
    Query<'w, 's, (&'static Browsed, &'static mut Media), (With<ChatRuntime>, Changed<Browsed>)>;

fn receive_browsed(
    mut messages: MessageReader<Browsed>,
    mut runtimes: Query<&mut Browsed, With<ChatRuntime>>,
) {
    let Ok(mut browsed) = runtimes.single_mut() else {
        return;
    };
    for update in messages.read() {
        if *browsed != *update {
            *browsed = update.clone();
        }
    }
}

fn project_media(mut runtimes: ChangedMediaPicker) {
    let Ok((browsed, mut media)) = runtimes.single_mut() else {
        return;
    };
    let mut entries = Vec::with_capacity(browsed.entries.len());
    for entry in &browsed.entries {
        entries.push(ChatMediaEntry {
            path: entry.path.clone(),
            name: entry.name.clone(),
            parent: entry.parent.clone(),
            mime_type: entry.mime_type.clone(),
            is_dir: entry.is_dir,
            preview_data_url: entry.preview_data_url.clone(),
        });
    }
    media.0 = ChatMediaState {
        request_id: browsed.request_id,
        query: browsed.query.clone(),
        entries,
        loading: false,
    };
}

fn emit_media(
    mut refreshes: MessageReader<RepublishChatUiState>,
    mut runtimes: Query<(Ref<Media>, &mut ChatUiStateProjection), With<ChatRuntime>>,
) {
    let refresh = refreshes.read().count() > 0;
    let Ok((media, mut projection)) = runtimes.single_mut() else {
        return;
    };
    if media.0.request_id == 0 || (!refresh && !media.is_changed()) {
        return;
    }
    projection.write(&media.0);
}

fn emit_attachments(
    mut refreshes: MessageReader<RepublishChatUiState>,
    attachments: Single<Ref<Attachments>, With<ChatRuntime>>,
    focus: Single<Ref<ChatPromptFocusRevision>, With<ChatRuntime>>,
    mut projection: Single<&mut ChatUiStateProjection, With<ChatRuntime>>,
) {
    let refresh = refreshes.read().count() > 0;
    if refresh || attachments.is_changed() {
        let payload = ChatAttachments {
            attachments: attachments.0.clone(),
        };
        projection.write(&payload);
    }
    if focus.0 > 0 && focus.is_changed() {
        projection.write(&ChatPromptFocusEffect { revision: focus.0 });
    }
}

fn spend_attachments(
    mut submitted: MessageReader<Submitted>,
    mut attachments: Single<&mut Attachments, With<ChatRuntime>>,
    mut focus: Single<&mut ChatPromptFocusRevision, With<ChatRuntime>>,
) {
    if submitted.read().count() == 0 || attachments.0.is_empty() {
        return;
    }
    attachments.0.clear();
    focus.next();
}

fn fold_attachments(
    mut asked: MessageReader<Attach>,
    mut attachments: Single<&mut Attachments, With<ChatRuntime>>,
    mut previews: Single<&mut AttachmentPreviews, With<ChatRuntime>>,
    mut focus: Single<&mut ChatPromptFocusRevision, With<ChatRuntime>>,
) {
    let mut changed = false;
    for Attach(added) in asked.read() {
        for attachment in added {
            if attachment.preview_data_url.is_empty() {
                continue;
            }
            previews
                .0
                .insert(attachment.path.clone(), attachment.clone());
        }
        changed |= ChatAttachments {
            attachments: added.clone(),
        }
        .merge_into(&mut attachments.0);
    }
    if changed {
        focus.next();
    }
}

fn remove_attachments(
    mut removed: MessageReader<RemoveAttachment>,
    mut attachments: Single<&mut Attachments, With<ChatRuntime>>,
    mut focus: Single<&mut ChatPromptFocusRevision, With<ChatRuntime>>,
) {
    let mut changed = false;
    for RemoveAttachment(path) in removed.read() {
        let previous = attachments.0.len();
        attachments.0.retain(|attachment| attachment.path != *path);
        changed |= attachments.0.len() != previous;
    }
    if changed {
        focus.next();
    }
}

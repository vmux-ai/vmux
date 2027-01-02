use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::time::{Duration, Instant};
use vmux_api::UiStatePatch;
use vmux_api::command_bar::{
    CommandBarUiState, CommandBarUiStatePatch, CommandPaletteDraftRequest,
    CommandPaletteMediaActivateRequest, CommandPaletteMediaDismissRequest,
    CommandPaletteMediaHighlightRequest, CommandPaletteMediaMoveRequest,
    CommandPaletteRemoveAttachmentRequest,
};
use vmux_api::prompt_media::{
    ChatAttachPaths, ChatAttachments, ChatMediaEntries, ChatMediaListRequest, ChatMediaReference,
    InlineMediaQuery, InlineMediaReplacement, PromptComposerAttachment, PromptMediaOption,
};
use vmux_ecs::time::{Clock, Deadline};
use vmux_ecs::{UiEvent, UiIpcEventPlugin, UiStateWrite};
use vmux_manifest::command::{HostsLauncher, RendersLauncherPanel};

use crate::{CommandBindingPlugin, CommandDispatch};

use super::request::{FileExtensionLabel, MediaRequestDelay, MediaResponsePending};
use super::{
    MediaRequestDebounce, OpenVersion, OpenVersionAcceptFn, PaletteDraftInput, PaletteSnapshot,
    PendingPalette, RequestDelay, RequestGeneration,
};

pub(super) struct PaletteMediaPlugin;

impl Plugin for PaletteMediaPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiIpcEventPlugin::<(
                CommandPaletteMediaMoveRequest,
                CommandPaletteMediaHighlightRequest,
                CommandPaletteMediaActivateRequest,
                CommandPaletteMediaDismissRequest,
            )>::default(),
            CommandBindingPlugin {
                registrations: &[
                    CommandBarMediaNextBinding::COMMAND_BINDING,
                    MediaPreviousBinding::COMMAND_BINDING,
                    CommandBarMediaChooseBinding::COMMAND_BINDING,
                    CommandBarMediaDismissBinding::COMMAND_BINDING,
                ],
            },
        ))
        .add_observer(update)
        .add_observer(remove_attachment)
        .add_observer(receive_attachments)
        .add_observer(receive_entries)
        .add_observer(dispatch)
        .add_observer(move_cursor)
        .add_observer(highlight)
        .add_observer(activate)
        .add_observer(dismiss)
        .add_systems(
            PreUpdate,
            attach.run_if(
                any_with_component::<RendersLauncherPanel>
                    .or_else(any_with_component::<HostsLauncher>),
            ),
        )
        .add_systems(
            Update,
            (
                queue.run_if(any_with_component::<PendingMediaQuery>),
                ApplyDeferred,
                request.run_if(
                    any_with_component::<MediaRequestDelay>
                        .or_else(any_with_component::<MediaResponsePending>),
                ),
            )
                .chain(),
        )
        .add_systems(
            PostUpdate,
            project
                .before(super::PaletteProjection)
                .run_if(any_with_component::<PaletteSnapshot>),
        );
    }
}

const MEDIA_DEBOUNCE: Duration = Duration::from_millis(300);

#[derive(Component, Default)]
pub(super) struct PaletteMedia {
    open: OpenVersion,
    start: bool,
    query: Option<String>,
    generation: RequestGeneration,
}

struct MediaInlineQuery<'a>(&'a str, bool);

impl From<MediaInlineQuery<'_>> for Option<String> {
    fn from(input: MediaInlineQuery<'_>) -> Self {
        if !input.1 || input.0.trim_start().starts_with('@') {
            return None;
        }
        InlineMediaQuery::try_from(input.0)
            .ok()
            .map(|query| query.query.to_string())
    }
}

#[derive(Component)]
struct PendingMediaQuery(Option<String>);

#[crate::command]
struct CommandBarMediaNextBinding;

#[crate::command(id = "command_bar_media_previous")]
struct MediaPreviousBinding;

#[crate::command]
struct CommandBarMediaChooseBinding;

#[crate::command]
struct CommandBarMediaDismissBinding;

fn attach(
    pages: Query<
        Entity,
        (
            Or<(With<RendersLauncherPanel>, With<HostsLauncher>)>,
            Without<PaletteMedia>,
        ),
    >,
    mut commands: Commands,
) {
    for page in &pages {
        commands.entity(page).insert(PaletteMedia::default());
    }
}

fn update(
    trigger: On<UiEvent<CommandPaletteDraftRequest>>,
    mut palettes: Query<(&mut PaletteMedia, &mut PaletteSnapshot)>,
    mut commands: Commands,
) {
    let target = trigger.event().page;
    let request = &trigger.event().payload;
    let Ok((mut media, mut snapshot)) = palettes.get_mut(target) else {
        return;
    };
    let Some(opened) = OpenVersionAcceptFn::from(&mut media.open)(request.open_id) else {
        return;
    };
    if opened {
        media.query = None;
        let _ = u64::from(&mut media.generation);
        snapshot.open_id = request.open_id;
        snapshot.media_query = None;
        snapshot.media_entries.clear();
        snapshot.media_options.clear();
        snapshot.media_loading = false;
        snapshot.media_selected = 0;
        snapshot.attachments.clear();
        snapshot.composer_attachments.clear();
        snapshot.attachment_sequence = 0;
    }
    media.start = request.start;
    let query = Option::from(MediaInlineQuery(&request.query, request.start));
    commands.entity(target).insert(PendingMediaQuery(query));
}

fn dispatch(
    trigger: On<CommandDispatch>,
    next: Query<(), With<CommandBarMediaNextBinding>>,
    previous: Query<(), With<MediaPreviousBinding>>,
    choose: Query<(), With<CommandBarMediaChooseBinding>>,
    dismiss: Query<(), With<CommandBarMediaDismissBinding>>,
    palettes: Query<&PaletteSnapshot>,
    mut commands: Commands,
) {
    let command = trigger.event().command;
    let target = trigger.event().invocation.caller;
    let Ok(snapshot) = palettes.get(target) else {
        return;
    };
    let open_id = snapshot.open_id;
    if next.contains(command) || previous.contains(command) {
        commands.trigger(UiEvent {
            page: target,
            payload: CommandPaletteMediaMoveRequest {
                open_id,
                next: next.contains(command),
            },
        });
    } else if choose.contains(command) {
        commands.trigger(UiEvent {
            page: target,
            payload: CommandPaletteMediaActivateRequest {
                open_id,
                index: None,
            },
        });
    } else if dismiss.contains(command) {
        commands.trigger(UiEvent {
            page: target,
            payload: CommandPaletteMediaDismissRequest { open_id },
        });
    }
}

fn move_cursor(
    trigger: On<UiEvent<CommandPaletteMediaMoveRequest>>,
    mut palettes: Query<(&PaletteMedia, &mut PaletteSnapshot)>,
) {
    let req = &trigger.event().payload;
    if let Ok((media, mut snap)) = palettes.get_mut(trigger.event().page)
        && media.open == req.open_id
        && media.start
    {
        let last = snap.media_entries.len().saturating_sub(1) as u32;
        snap.media_selected = if req.next {
            snap.media_selected.saturating_add(1).min(last)
        } else {
            snap.media_selected.saturating_sub(1)
        };
    }
}

fn highlight(
    trigger: On<UiEvent<CommandPaletteMediaHighlightRequest>>,
    mut palettes: Query<(&PaletteMedia, &mut PaletteSnapshot)>,
) {
    let req = &trigger.event().payload;
    if let Ok((media, mut snap)) = palettes.get_mut(trigger.event().page)
        && media.open == req.open_id
        && media.start
    {
        snap.media_selected = req
            .index
            .min(snap.media_entries.len().saturating_sub(1) as u32);
    }
}

fn activate(
    trigger: On<UiEvent<CommandPaletteMediaActivateRequest>>,
    mut palettes: Query<(&PaletteMedia, &mut PaletteDraftInput, &PaletteSnapshot)>,
    mut commands: Commands,
) {
    let target = trigger.event().page;
    let request = &trigger.event().payload;
    let Ok((media, mut draft, snapshot)) = palettes.get_mut(target) else {
        return;
    };
    if media.open != request.open_id || !media.start {
        return;
    }
    let Some(entry) = snapshot
        .media_entries
        .get(request.index.unwrap_or(snapshot.media_selected) as usize)
        .cloned()
    else {
        return;
    };
    let Ok(query) = InlineMediaQuery::try_from(draft.query.as_str()) else {
        return;
    };
    let reference = String::from(ChatMediaReference(&entry));
    let replacement = if entry.is_dir {
        format!("@{reference}/")
    } else {
        commands.trigger(UiEvent {
            page: target,
            payload: ChatAttachPaths {
                paths: vec![entry.path],
            },
        });
        String::new()
    };
    draft.query = String::from(InlineMediaReplacement(query, &draft.query, &replacement));
    draft.selected = 0;
    draft.navigating = false;
    draft.input_revision = draft.input_revision.wrapping_add(1).max(1);
    let next_query = InlineMediaQuery::try_from(draft.query.as_str())
        .ok()
        .map(|query| query.query.to_string());
    commands
        .entity(target)
        .insert(PendingMediaQuery(next_query));
}

fn dismiss(
    trigger: On<UiEvent<CommandPaletteMediaDismissRequest>>,
    mut palettes: Query<(&PaletteMedia, &mut PaletteDraftInput, &PaletteSnapshot)>,
    mut commands: Commands,
) {
    let target = trigger.event().page;
    let request = &trigger.event().payload;
    let Ok((media, mut draft, _snapshot)) = palettes.get_mut(target) else {
        return;
    };
    if media.open != request.open_id || !media.start {
        return;
    }
    let Ok(query) = InlineMediaQuery::try_from(draft.query.as_str()) else {
        return;
    };
    draft.query = String::from(InlineMediaReplacement(query, &draft.query, ""));
    draft.selected = 0;
    draft.navigating = false;
    draft.input_revision = draft.input_revision.wrapping_add(1).max(1);
    commands.entity(target).insert(PendingMediaQuery(None));
}

fn remove_attachment(
    trigger: On<UiEvent<CommandPaletteRemoveAttachmentRequest>>,
    mut palettes: Query<(&PaletteMedia, &mut PaletteSnapshot)>,
) {
    let request = &trigger.event().payload;
    if let Ok((media, mut snapshot)) = palettes.get_mut(trigger.event().page)
        && media.open == request.open_id
    {
        snapshot
            .attachments
            .retain(|attachment| attachment.path != request.path);
    }
}

fn receive_attachments(
    trigger: On<UiStateWrite<CommandBarUiState>>,
    mut palettes: Query<(&PaletteMedia, &mut PaletteSnapshot)>,
) {
    let Some(response) =
        <CommandBarUiStatePatch as UiStatePatch<ChatAttachments>>::payload(&trigger.event().update)
    else {
        return;
    };
    let Ok((media, mut snapshot)) = palettes.get_mut(trigger.event().webview) else {
        return;
    };
    if !media.start {
        return;
    }
    let merged = ChatAttachments::from((snapshot.attachments.clone(), response));
    if merged.attachments != snapshot.attachments {
        snapshot.attachments = merged.attachments;
        snapshot.attachment_sequence = snapshot.attachment_sequence.wrapping_add(1).max(1);
    }
}

fn receive_entries(
    trigger: On<UiStateWrite<CommandBarUiState>>,
    mut palettes: Query<(&PaletteMedia, &mut PaletteSnapshot)>,
    pending: Query<(Entity, &MediaResponsePending)>,
    mut commands: Commands,
) {
    let Some(response) = <CommandBarUiStatePatch as UiStatePatch<ChatMediaEntries>>::payload(
        &trigger.event().update,
    ) else {
        return;
    };
    let target = trigger.event().webview;
    for (entity, request) in &pending {
        if request.target == target
            && request.generation == response.request_id
            && request.query == response.query
        {
            commands.entity(entity).despawn();
        }
    }
    let Ok((media, mut snapshot)) = palettes.get_mut(target) else {
        return;
    };
    if !media.start
        || media.generation != response.request_id
        || media.query.as_deref() != Some(response.query.as_str())
    {
        return;
    }
    snapshot.media_entries.clone_from(&response.entries);
    snapshot.media_loading = false;
    snapshot.media_selected = snapshot
        .media_selected
        .min(snapshot.media_entries.len().saturating_sub(1) as u32);
}

fn queue(
    pending: Query<(Entity, &PendingMediaQuery)>,
    existing_delays: Query<(Entity, &MediaRequestDelay)>,
    mut palettes: Query<(&mut PaletteMedia, &mut PaletteSnapshot)>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    for (target, pending) in &pending {
        commands.entity(target).remove::<PendingMediaQuery>();
        let Ok((mut media, mut snapshot)) = palettes.get_mut(target) else {
            continue;
        };
        if media.query == pending.0 {
            continue;
        }
        for (delay_entity, delay) in &existing_delays {
            if delay.0.target == target {
                commands.entity(delay_entity).despawn();
            }
        }
        media.query.clone_from(&pending.0);
        let generation = u64::from(&mut media.generation);
        snapshot.media_query.clone_from(&pending.0);
        snapshot.media_entries.clear();
        snapshot.media_options.clear();
        snapshot.media_loading = pending.0.is_some();
        snapshot.media_selected = 0;
        let Some(query) = pending.0.clone() else {
            continue;
        };
        let delay = MediaRequestDelay(RequestDelay::from((
            target,
            generation,
            query,
            clock.as_deref(),
            MEDIA_DEBOUNCE,
        )));
        let mut spawned = commands.spawn((
            Name::new("Command Palette Media Request"),
            delay,
            PendingPalette,
        ));
        if let Some(clock) = clock.as_deref() {
            spawned.insert(Deadline::<MediaRequestDebounce>::from((
                clock,
                MEDIA_DEBOUNCE,
            )));
        }
    }
}

fn request(
    delays: Query<(
        Entity,
        &MediaRequestDelay,
        Has<Deadline<MediaRequestDebounce>>,
    )>,
    pending: Query<(Entity, &MediaResponsePending)>,
    media: Query<&PaletteMedia>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    for (entity, req) in &pending {
        let valid = media.get(req.target).is_ok_and(|state| {
            state.generation == req.generation && state.query.as_deref() == Some(req.query.as_str())
        });
        if !valid {
            commands.entity(entity).despawn();
        }
    }
    for (entity, delay, has_deadline) in &delays {
        let now = clock.as_deref().map_or_else(Instant::now, Instant::from);
        if now < delay.0.due {
            let remaining = delay.0.due.saturating_duration_since(now);
            if !has_deadline && let Some(clock) = clock.as_deref() {
                commands
                    .entity(entity)
                    .insert(Deadline::<MediaRequestDebounce>::from((clock, remaining)));
            }
            continue;
        }
        if !media.get(delay.0.target).is_ok_and(|media| {
            media.generation == delay.0.generation
                && media.query.as_deref() == Some(delay.0.query.as_str())
        }) {
            commands.entity(entity).despawn();
            continue;
        }
        commands
            .entity(entity)
            .remove::<(
                MediaRequestDelay,
                PendingPalette,
                Deadline<MediaRequestDebounce>,
            )>()
            .insert(MediaResponsePending {
                target: delay.0.target,
                generation: delay.0.generation,
                query: delay.0.query.clone(),
            });
        commands.trigger(UiEvent {
            page: delay.0.target,
            payload: ChatMediaListRequest {
                request_id: delay.0.generation,
                query: delay.0.query.clone(),
            },
        });
    }
}

fn project(mut snapshots: Query<&mut PaletteSnapshot, Changed<PaletteSnapshot>>) {
    for mut snapshot in &mut snapshots {
        let options: Vec<_> = snapshot
            .media_entries
            .iter()
            .map(|entry| PromptMediaOption {
                key: format!("media-{}", entry.path),
                name: entry.name.clone(),
                display_path: String::from(entry),
                preview_data_url: entry.preview_data_url.clone(),
                label: String::from(FileExtensionLabel(&entry.name)),
                is_dir: entry.is_dir,
            })
            .collect();
        if snapshot.media_options != options {
            snapshot.media_options = options;
        }
        let attachments: Vec<_> = snapshot
            .attachments
            .iter()
            .enumerate()
            .map(|(index, attachment)| PromptComposerAttachment {
                key: format!("attachment-{}", attachment.path),
                name: attachment.name.clone(),
                label: String::from(FileExtensionLabel(&attachment.name)),
                preview_data_url: attachment.preview_data_url.clone(),
                remove_index: Some(index as u32),
            })
            .collect();
        if snapshot.composer_attachments != attachments {
            snapshot.composer_attachments = attachments;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_api::command_bar::OpenId;
    use vmux_api::prompt_media::ChatMediaEntry;

    #[test]
    fn file_prefix_bypasses_the_inline_media_picker() {
        assert_eq!(
            Option::<String>::from(MediaInlineQuery("@main.rs", true)),
            None
        );
        assert_eq!(
            Option::from(MediaInlineQuery("inspect @photo", true)),
            Some("photo".to_string())
        );
    }

    #[test]
    fn navigation_and_dismiss_update_host_state() {
        let mut app = App::new();
        app.add_observer(move_cursor)
            .add_observer(dismiss)
            .add_systems(Update, queue);
        let open_id = OpenId(7);
        let mut media = PaletteMedia::default();
        assert_eq!(
            OpenVersionAcceptFn::from(&mut media.open)(open_id),
            Some(true)
        );
        media.start = true;
        media.query = Some("pic".to_string());
        let page = app
            .world_mut()
            .spawn((
                media,
                PaletteDraftInput {
                    open_id,
                    query: "show @pic".to_string(),
                    ..Default::default()
                },
                PaletteSnapshot {
                    open_id,
                    media_query: Some("pic".to_string()),
                    media_entries: vec![
                        ChatMediaEntry {
                            path: "/tmp/one.png".to_string(),
                            name: "one.png".to_string(),
                            ..Default::default()
                        },
                        ChatMediaEntry {
                            path: "/tmp/two.png".to_string(),
                            name: "two.png".to_string(),
                            ..Default::default()
                        },
                    ],
                    media_selected: 1,
                    ..Default::default()
                },
            ))
            .id();

        app.world_mut().trigger(vmux_ecs::UiEvent {
            page,
            payload: CommandPaletteMediaMoveRequest {
                open_id,
                next: false,
            },
        });

        assert_eq!(
            app.world()
                .get::<PaletteSnapshot>(page)
                .unwrap()
                .media_selected,
            0
        );

        app.world_mut().trigger(vmux_ecs::UiEvent {
            page,
            payload: CommandPaletteMediaDismissRequest { open_id },
        });
        app.update();

        let input = app.world().get::<PaletteDraftInput>(page).unwrap();
        assert_eq!(input.query, "show ");
        assert_eq!(input.input_revision, 1);
        let snapshot = app.world().get::<PaletteSnapshot>(page).unwrap();
        assert_eq!(snapshot.media_query, None);
        assert!(snapshot.media_entries.is_empty());
        assert_eq!(snapshot.media_selected, 0);
    }
}

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_cef::prelude::{Browsers, can_emit_to};
use vmux_contract::event::{
    ConfigFormat, FileConfigEvent, FileErrorEvent, FileViewMode, FileViewModeSet,
};
use vmux_ecs::page::PageReady;
use vmux_ecs::{UiEvent, UiIpcEventPlugin};

use crate::event::DocumentConfigInput;
use crate::host::editing::document::ReplaceTextRequest;
use crate::host::editor::{EditReadOnly, Editor, FileDocumentRevision, FileView};
use crate::host::status::{FileInitialMetaSent, SharedFileViewMode};

use codec::ParsedConfig;
pub(crate) use codec::{ConfigFormatCodec, ConfigPath};
pub(crate) use mutate::ConfigMutator;
use project::SectionProjector;

mod codec;
mod mutate;
mod project;

pub(crate) struct ConfigFormPlugin;

impl Plugin for ConfigFormPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiIpcEventPlugin::<(DocumentConfigInput,)>::default())
            .add_observer(on_view_mode_set)
            .add_observer(on_edit)
            .add_systems(Update, (invalidate_on_buffer_change, send).chain());
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(crate) struct ConfigFormSent;

#[derive(Component, Default)]
struct ConfigTextFingerprint(u64);

fn on_edit(
    trigger: On<UiEvent<DocumentConfigInput>>,
    q: Query<(EditReadOnly, &FileDocumentRevision)>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((edit, revision)) = q.get(entity) else {
        return;
    };
    if revision.0 != trigger.event().payload.revision {
        return;
    }
    let Ok(format) = ConfigFormat::try_from(ConfigPath(&edit.core.buffer.path)) else {
        return;
    };
    let text = edit.core.buffer.rope.to_string();
    let ParsedConfig { header, mut node } = match ParsedConfig::try_from((format, text.as_str())) {
        Ok(parsed) => parsed,
        Err(message) => {
            commands.trigger(vmux_contract::FileUiStateWrite::from_event(
                entity,
                &FileErrorEvent {
                    message,
                    undecodable: false,
                },
            ));
            return;
        }
    };
    if let Err(message) = <()>::try_from(ConfigMutator(&mut node, &trigger.event().payload.edit)) {
        commands.trigger(vmux_contract::FileUiStateWrite::from_event(
            entity,
            &FileErrorEvent {
                message,
                undecodable: false,
            },
        ));
        return;
    }
    let updated = match String::try_from(ConfigFormatCodec {
        format,
        header: header.as_deref(),
        node: &node,
    }) {
        Ok(serialized) => serialized,
        Err(message) => {
            commands.trigger(vmux_contract::FileUiStateWrite::from_event(
                entity,
                &FileErrorEvent {
                    message,
                    undecodable: false,
                },
            ));
            return;
        }
    };
    if updated == text {
        return;
    }
    commands.trigger(ReplaceTextRequest {
        entity,
        document: Some(edit.core.revision.identity),
        text: updated,
    });
}

fn on_view_mode_set(
    trigger: On<UiEvent<FileViewModeSet>>,
    files: Query<&FileView>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    if trigger.event().payload.mode == FileViewMode::Form
        && let Ok(file) = files.get(entity)
        && ConfigFormat::try_from(ConfigPath(&file.path)).is_ok()
    {
        commands.entity(entity).remove::<ConfigFormSent>();
    }
}

fn invalidate_on_buffer_change(
    mut files: Populated<
        (
            Entity,
            &FileView,
            EditReadOnly,
            Option<&mut ConfigTextFingerprint>,
        ),
        With<ConfigFormSent>,
    >,
    mut commands: Commands,
) {
    for (entity, file, edit, fp) in &mut files {
        if ConfigFormat::try_from(ConfigPath(&file.path)).is_err() {
            continue;
        }
        let text = edit.core.buffer.rope.to_string();
        let hash = TextDigest::from(text.as_str()).0;
        match fp {
            Some(mut current) => {
                if current.0 != hash {
                    current.0 = hash;
                    commands.entity(entity).remove::<ConfigFormSent>();
                }
            }
            None => {
                commands
                    .entity(entity)
                    .insert(ConfigTextFingerprint(hash))
                    .remove::<ConfigFormSent>();
            }
        }
    }
}

fn send(
    mode: Single<&SharedFileViewMode>,
    pending: Populated<
        (Entity, &FileView, &FileDocumentRevision, EditReadOnly),
        (
            Without<ConfigFormSent>,
            With<PageReady>,
            With<FileInitialMetaSent>,
            With<Editor>,
        ),
    >,
    browsers: NonSend<Browsers>,
    mut commands: Commands,
) {
    let _ = mode;
    for (entity, file, revision, edit) in &pending {
        let Ok(format) = ConfigFormat::try_from(ConfigPath(&file.path)) else {
            commands.entity(entity).insert(ConfigFormSent);
            continue;
        };
        if !can_emit_to(&browsers, &entity) {
            continue;
        }
        let text = edit.core.buffer.rope.to_string();
        let hash = TextDigest::from(text.as_str()).0;
        let event = match ParsedConfig::try_from((format, text.as_str())) {
            Ok(parsed) => FileConfigEvent::from(SectionProjector {
                format,
                revision: revision.0,
                root: &parsed.node,
            }),
            Err(error) => FileConfigEvent {
                format,
                sections: Vec::new(),
                parse_error: Some(error),
                revision: revision.0,
            },
        };
        commands.trigger(vmux_contract::FileUiStateWrite::from_event(entity, &event));
        commands
            .entity(entity)
            .insert((ConfigFormSent, ConfigTextFingerprint(hash)));
    }
}

#[derive(Clone, Copy)]
struct TextDigest(u64);

impl From<&str> for TextDigest {
    fn from(text: &str) -> Self {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in text.as_bytes() {
            h ^= u64::from(*byte);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        Self(h)
    }
}

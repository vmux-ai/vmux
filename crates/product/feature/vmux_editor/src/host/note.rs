use crate::event::DocumentPropertyInput;
use crate::host::editor::EditReadOnly;
use std::collections::BTreeMap;
use std::path::PathBuf;
use vmux_ecs::page::PageReady;
use vmux_ecs::{UiEvent, UiIpcEventPlugin};

use bevy_app::prelude::*;
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::Commands;
use bevy_ecs::prelude::*;
use vmux_cef::prelude::Browsers;
use vmux_contract::event::{
    FileNoteEditDismissRequest, FileNoteEditRequest, FileNoteEvent,
    FileNotePropertiesToggleRequest, FilePropertyDraftRequest, FilePropertyDraftState,
    FileViewMode, NoteBlockKind,
};

use crate::host::editor::{Editor, FileView};
use crate::host::markdown::ParsedNote;
use crate::host::note_links::{NoteBlockLinkApplier, NoteBlockLinkCollector};
use crate::host::status::{FileInitialMetaSent, SharedFileViewMode};

pub(crate) struct NotePlugin;

impl Plugin for NotePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiIpcEventPlugin::<(
            FileNoteEditRequest,
            FileNoteEditDismissRequest,
            FilePropertyDraftRequest,
            FileNotePropertiesToggleRequest,
        )>::default())
            .add_observer(start_edit)
            .add_observer(dismiss_edit)
            .add_observer(edit_property)
            .add_observer(toggle_properties)
            .add_observer(commit_property)
            .add_observer(render)
            .add_observer(emit_resolved)
            .add_systems(
                Update,
                (
                    clear_editing,
                    mark_notes_on_knowledge_change,
                    send.after(clear_editing)
                        .after(mark_notes_on_knowledge_change),
                ),
            );
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(crate) struct NoteSent;

#[derive(Component, Clone, Copy)]
#[component(storage = "SparseSet")]
pub(crate) struct NoteRevealLine(pub(crate) u32);

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(crate) struct NoteEditing;

#[derive(Component, Clone, Default)]
struct NotePresentation {
    properties_open: bool,
    drafts: BTreeMap<String, FilePropertyDraftState>,
}

fn send(
    pending: Populated<
        Entity,
        (
            Without<NoteSent>,
            With<PageReady>,
            With<FileInitialMetaSent>,
            With<FileView>,
            With<Editor>,
        ),
    >,
    mut commands: Commands,
) {
    for entity in &pending {
        commands.trigger(RenderRequest::from(entity));
    }
}

#[derive(EntityEvent)]
pub(crate) struct RenderRequest {
    #[event_target]
    entity: Entity,
}

impl From<Entity> for RenderRequest {
    fn from(entity: Entity) -> Self {
        Self { entity }
    }
}

#[derive(Component, Clone)]
struct PendingNoteEmit {
    path: PathBuf,
    title: String,
    properties: Vec<vmux_api::knowledge::KnowledgeProperty>,
    properties_open: bool,
    property_drafts: Vec<FilePropertyDraftState>,
    cursor_line: u32,
    editing: bool,
    reveal_line: Option<u32>,
}

fn render(
    request: On<RenderRequest>,
    mode: Single<&SharedFileViewMode>,
    vaults: Query<&vmux_contract::knowledge::LiveKnowledgeVault>,
    notes: Query<
        (
            Entity,
            &FileView,
            EditReadOnly,
            Option<&NoteRevealLine>,
            Option<&NoteEditing>,
            Option<&NotePresentation>,
        ),
        With<PageReady>,
    >,
    browsers: NonSend<Browsers>,
    mut commands: Commands,
) {
    if mode.0 != FileViewMode::Note {
        return;
    }
    let entity = request.entity;
    let Ok((_, file, edit, reveal, editing, presentation)) = notes.get(entity) else {
        return;
    };
    if !ParsedNote::supports(&file.path) {
        commands.entity(entity).insert(NoteSent);
        return;
    }
    if !browsers.can_emit_to(&entity) {
        return;
    }
    let Some(note) = edit.parsed_note() else {
        commands.entity(entity).insert(NoteSent);
        return;
    };
    let missing_presentation = presentation.is_none();
    let presentation = presentation.cloned().unwrap_or_else(|| NotePresentation {
        properties_open: !note.properties.is_empty(),
        drafts: BTreeMap::new(),
    });
    if missing_presentation {
        commands.entity(entity).insert(presentation.clone());
    }
    let pending = PendingNoteEmit {
        path: file.path.clone(),
        title: note.title,
        properties: note.properties,
        properties_open: presentation.properties_open,
        property_drafts: presentation.drafts.values().cloned().collect(),
        cursor_line: edit.cursor_line(),
        editing: editing.is_some(),
        reveal_line: reveal.map(|line| line.0),
    };
    if vaults
        .iter()
        .next()
        .is_some_and(|vault| vault.loaded && file.path.starts_with(&vault.root))
    {
        let links = NoteBlockLinkCollector::collect(&note.blocks);
        commands.entity(entity).insert(pending);
        commands.trigger(vmux_contract::knowledge::ResolveNoteGraphRequest {
            entity,
            path: file.path.clone(),
            links,
        });
        return;
    }
    let event = BuiltNoteEvent::from((pending, note.blocks, Vec::new())).0;
    commands.trigger(vmux_contract::FileUiStateWrite::from_event(entity, &event));
    commands
        .entity(entity)
        .insert(NoteSent)
        .remove::<NoteRevealLine>();
}

fn emit_resolved(
    trigger: On<vmux_contract::knowledge::NoteGraphResolved>,
    pending: Query<&PendingNoteEmit>,
    notes: Query<(&FileView, EditReadOnly), With<PageReady>>,
    browsers: NonSend<Browsers>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(pending) = pending.get(entity).cloned() else {
        return;
    };
    let resolved = trigger.event();
    if pending.path != resolved.path {
        return;
    }
    commands.entity(entity).remove::<PendingNoteEmit>();
    let Ok((file, edit)) = notes.get(entity) else {
        return;
    };
    if file.path != resolved.path || !browsers.can_emit_to(&entity) {
        return;
    }
    let Some(mut note) = edit.parsed_note() else {
        commands.entity(entity).insert(NoteSent);
        return;
    };
    NoteBlockLinkApplier(&mut note.blocks).apply(&resolved.links);
    let event = BuiltNoteEvent::from((pending, note.blocks, resolved.references.clone())).0;
    commands.trigger(vmux_contract::FileUiStateWrite::from_event(entity, &event));
    commands
        .entity(entity)
        .insert(NoteSent)
        .remove::<NoteRevealLine>();
}

#[derive(serde::Serialize)]
struct BuiltNoteEvent(FileNoteEvent);

impl
    From<(
        PendingNoteEmit,
        Vec<vmux_contract::event::NoteBlock>,
        Vec<vmux_api::knowledge::KnowledgeReference>,
    )> for BuiltNoteEvent
{
    fn from(
        (pending, blocks, references): (
            PendingNoteEmit,
            Vec<vmux_contract::event::NoteBlock>,
            Vec<vmux_api::knowledge::KnowledgeReference>,
        ),
    ) -> Self {
        let cursor_line = pending.cursor_line;
        let active = blocks
            .iter()
            .position(|block| block.start_line <= cursor_line && cursor_line < block.end_line)
            .or_else(|| {
                blocks
                    .iter()
                    .rposition(|block| block.start_line <= cursor_line)
            })
            .or_else(|| (!blocks.is_empty()).then_some(0))
            .map(|index| index as u32);
        let edit_line = pending
            .editing
            .then_some(())
            .and(active)
            .and_then(|index| blocks.get(index as usize))
            .filter(|block| matches!(block.block, NoteBlockKind::List { .. }))
            .map(|_| cursor_line);
        Self(FileNoteEvent {
            title: pending.title,
            properties: pending.properties,
            properties_open: pending.properties_open,
            property_drafts: pending.property_drafts,
            blocks,
            active,
            editing: pending.editing,
            edit_line,
            references,
            reveal_line: pending.reveal_line,
        })
    }
}

fn start_edit(
    trigger: On<UiEvent<FileNoteEditRequest>>,
    files: Query<(), With<FileView>>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    if !files.contains(entity) {
        return;
    }
    commands
        .entity(entity)
        .insert(NoteEditing)
        .remove::<NoteSent>();
}

fn dismiss_edit(trigger: On<UiEvent<FileNoteEditDismissRequest>>, mut commands: Commands) {
    commands
        .entity(trigger.event().page)
        .remove::<NoteEditing>()
        .remove::<NoteSent>();
}

fn edit_property(
    trigger: On<UiEvent<FilePropertyDraftRequest>>,
    mut presentations: Query<&mut NotePresentation>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok(mut presentation) = presentations.get_mut(entity) else {
        return;
    };
    let draft = trigger.event().payload.draft.clone();
    presentation
        .drafts
        .insert(draft.original_key.clone(), draft);
    commands.entity(entity).remove::<NoteSent>();
}

fn toggle_properties(
    trigger: On<UiEvent<FileNotePropertiesToggleRequest>>,
    mut presentations: Query<&mut NotePresentation>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok(mut presentation) = presentations.get_mut(entity) else {
        return;
    };
    presentation.properties_open = !presentation.properties_open;
    commands.entity(entity).remove::<NoteSent>();
}

fn commit_property(
    trigger: On<UiEvent<DocumentPropertyInput>>,
    mut presentations: Query<(&mut NotePresentation, &super::editor::FileDocumentRevision)>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok((mut presentation, revision)) = presentations.get_mut(entity) else {
        return;
    };
    if revision.0 != trigger.event().payload.revision {
        return;
    }
    presentation
        .drafts
        .remove(&trigger.event().payload.edit.original_key);
    commands.entity(entity).remove::<NoteSent>();
}

fn clear_editing(files: Populated<Entity, Changed<FileView>>, mut commands: Commands) {
    for entity in &files {
        commands.entity(entity).remove::<NoteEditing>();
    }
}

fn mark_notes_on_knowledge_change(
    _vaults: Populated<(), Changed<vmux_contract::knowledge::LiveKnowledgeVault>>,
    files: Populated<Entity, With<FileView>>,
    mut commands: Commands,
) {
    for entity in &files {
        commands.entity(entity).remove::<NoteSent>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn property_submission_clears_only_the_current_documents_draft() {
        let mut app = App::new();
        app.add_plugins(NotePlugin);
        let revision = super::super::editor::FileDocumentRevision::default();
        let entity = app
            .world_mut()
            .spawn((
                revision,
                NotePresentation {
                    properties_open: true,
                    drafts: BTreeMap::from([(
                        "title".into(),
                        FilePropertyDraftState {
                            original_key: "title".into(),
                            key: "title".into(),
                            scalar: "draft".into(),
                            item: String::new(),
                        },
                    )]),
                },
            ))
            .id();
        let edit = vmux_contract::event::FilePropertyEdit {
            original_key: "title".into(),
            key: "title".into(),
            kind: vmux_api::knowledge::KnowledgePropertyKind::Text,
            values: vec!["committed".into()],
            remove: false,
        };
        app.world_mut().trigger(UiEvent {
            page: entity,
            payload: DocumentPropertyInput {
                revision: revision.0 + 1,
                edit: edit.clone(),
            },
        });
        assert!(
            app.world()
                .get::<NotePresentation>(entity)
                .unwrap()
                .drafts
                .contains_key("title")
        );
        app.world_mut().trigger(UiEvent {
            page: entity,
            payload: DocumentPropertyInput {
                revision: revision.0,
                edit,
            },
        });
        assert!(
            !app.world()
                .get::<NotePresentation>(entity)
                .unwrap()
                .drafts
                .contains_key("title")
        );
    }
}

use crate::event::DocumentPropertyInput;
use crate::host::editor::EditReadOnly;
use std::collections::{BTreeMap, HashSet};
use vmux_ecs::{UiEvent, UiIpcEventPlugin};

use bevy_app::prelude::*;
use bevy_app::prelude::{App, Plugin};
use bevy_cef::prelude::Browsers;
use bevy_ecs::prelude::Commands;
use bevy_ecs::prelude::*;
use vmux_ecs::event::{
    FileNoteEditDismissRequest, FileNoteEditRequest, FileNoteEvent,
    FileNotePropertiesToggleRequest, FilePropertyDraftRequest, FilePropertyDraftState,
    FileViewMode, NoteBlockKind,
};

use crate::host::editor::{Editor, FileView};
use crate::host::markdown::ParsedNote;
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

type ReadyNote = (
    Without<NoteSent>,
    With<vmux_ecs::page::PageReady>,
    With<FileInitialMetaSent>,
);

type ReadyNotes<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static FileView,
        EditReadOnly,
        Option<&'static NoteRevealLine>,
        Option<&'static NoteEditing>,
        Option<&'static NotePresentation>,
    ),
    With<vmux_ecs::page::PageReady>,
>;

fn send(pending: Query<Entity, (ReadyNote, With<FileView>, With<Editor>)>, mut commands: Commands) {
    for entity in &pending {
        commands.trigger(RenderRequest::new(entity));
    }
}

#[derive(EntityEvent)]
pub(crate) struct RenderRequest {
    #[event_target]
    entity: Entity,
}

impl RenderRequest {
    pub(crate) fn new(entity: Entity) -> Self {
        Self { entity }
    }
}

fn render(
    request: On<RenderRequest>,
    mode: Single<&SharedFileViewMode>,
    graph: vmux_knowledge::KnowledgeGraph,
    notes: ReadyNotes,
    browsers: NonSend<Browsers>,
    mut commands: Commands,
) {
    if mode.0 != FileViewMode::Note {
        return;
    }
    let index = graph.index();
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
    let Some(mut note) = edit.parsed_note() else {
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
    let references = index
        .filter(|(_, index)| index.loaded && file.path.starts_with(&index.root))
        .map(|(owner, _)| {
            graph.resolve_blocks(owner, &file.path, &mut note.blocks);
            let mut references = graph.backlinks(owner, &file.path);
            let linked = references
                .iter()
                .map(|reference| reference.path.clone())
                .collect::<HashSet<_>>();
            references.extend(graph.unlinked_mentions_excluding(owner, &file.path, 32, &linked));
            references
                .into_iter()
                .map(|reference| vmux_knowledge::KnowledgeReference {
                    title: reference.title,
                    path: reference.path.to_string_lossy().into_owned(),
                    line: reference.line,
                    preview: reference.preview,
                    unlinked: reference.unlinked,
                })
                .collect()
        })
        .unwrap_or_default();
    let cursor_line = edit.cursor_line();
    let active = note
        .blocks
        .iter()
        .position(|block| block.start_line <= cursor_line && cursor_line < block.end_line)
        .or_else(|| {
            note.blocks
                .iter()
                .rposition(|block| block.start_line <= cursor_line)
        })
        .or_else(|| (!note.blocks.is_empty()).then_some(0))
        .map(|index| index as u32);
    let edit_line = editing
        .is_some()
        .then_some(())
        .and(active)
        .and_then(|index| note.blocks.get(index as usize))
        .filter(|block| matches!(block.block, NoteBlockKind::List { .. }))
        .map(|_| edit.cursor_line());
    commands.trigger(vmux_ecs::FileUiStateWrite::from_event(
        entity,
        &FileNoteEvent {
            title: note.title,
            properties: note.properties,
            properties_open: presentation.properties_open,
            property_drafts: presentation.drafts.values().cloned().collect(),
            blocks: note.blocks,
            active,
            editing: editing.is_some(),
            edit_line,
            references,
            reveal_line: reveal.map(|line| line.0),
        },
    ));
    commands
        .entity(entity)
        .insert(NoteSent)
        .remove::<NoteRevealLine>();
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

fn clear_editing(files: Query<Entity, Changed<FileView>>, mut commands: Commands) {
    for entity in &files {
        commands.entity(entity).remove::<NoteEditing>();
    }
}

fn mark_notes_on_knowledge_change(
    indexes: Query<Ref<vmux_knowledge::KnowledgeIndex>, With<vmux_knowledge::LiveKnowledge>>,
    files: Query<Entity, With<FileView>>,
    mut commands: Commands,
) {
    let Ok(index) = indexes.single() else {
        return;
    };
    if !index.is_changed() {
        return;
    }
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
        let edit = vmux_ecs::event::FilePropertyEdit {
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

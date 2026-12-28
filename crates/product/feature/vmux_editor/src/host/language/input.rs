use std::time::Duration;
use vmux_ecs::{Dirty, UiEvent, UiIpcSet};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_time::Real;
use bevy_time::prelude::*;
use vmux_contract::event::*;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, DeadlineReached};
use vmux_lsp::Lookup;

use super::{
    EditorCodeActionRequest, EditorDeclarationRequest, EditorFormatDocumentRequest,
    EditorFormatSelectionRequest, EditorImplementationRequest, EditorRenameRequest,
    EditorTypeDefinitionRequest, FileRenamePrompt, LspChangeElapsed,
};
use crate::event::*;
use crate::host::editor::{EditReadOnly, EditReadOnlyItem, FileView};
use crate::host::markdown::ParsedNote;
use crate::lsp::manager::{
    BuiltLspRequest, CapturedBuffers, LspRequestInput, LspSynced, OpenDocParent, ReqKind,
    SnapshotView,
};

pub(super) struct InputPlugin;

impl Plugin for InputPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DeadlinePlugin::<LspChangeElapsed>::default())
            .add_observer(on_flush_deadline)
            .add_observer(request_hover)
            .add_observer(dismiss_hover)
            .add_observer(request_definition)
            .add_observer(request_references)
            .add_observer(request_rename)
            .add_observer(edit_rename)
            .add_observer(dismiss_rename)
            .add_observer(open_command_palette)
            .add_observer(request_code_action)
            .add_observer(request_declaration)
            .add_observer(request_type_definition)
            .add_observer(request_implementation)
            .add_observer(request_format_document)
            .add_observer(request_format_selection)
            .add_observer(request_rename_prompt)
            .add_observer(copy_selection)
            .add_observer(cut_selection)
            .add_observer(paste)
            .add_observer(select_occurrences)
            .add_observer(request_completion)
            .add_systems(
                Update,
                flush_lsp_changes
                    .before(vmux_lsp::Set::Documents)
                    .after(UiIpcSet::Dispatch),
            );
    }
}

fn request_hover(
    trigger: On<UiEvent<FileHoverRequest>>,
    views: Query<(
        EditReadOnly,
        Option<&LspSynced>,
        Has<Dirty<LspChangeElapsed>>,
    )>,
    lookup: Lookup,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let request = trigger.event().payload;
    let Ok((edit, synced, unsent)) = views.get(entity) else {
        return;
    };
    let (line, utf16_col, char_col, _) = edit.lsp_position_at_cell(request.line, request.col);
    if let Some(request) = BuiltLspRequest::from(LspRequestInput {
        entity,
        path: &edit.core.buffer.path,
        content_version: edit.core.content_version(),
        synced,
        unsent,
        lookup: &lookup,
        method: "textDocument/hover",
        extra: serde_json::json!({ "position": { "line": line, "character": utf16_col } }),
        kind: ReqKind::Hover {
            line,
            col: char_col as u32,
        },
        buffers: None,
    })
    .0
    {
        commands.spawn(request.bundle());
    }
}

fn dismiss_hover(trigger: On<UiEvent<FileHoverDismissRequest>>, mut commands: Commands) {
    commands.trigger(vmux_contract::FileUiStateWrite::from_event(
        trigger.event().page,
        &FileHoverState::default(),
    ));
}

fn request_definition(
    trigger: On<UiEvent<FileDefinitionRequest>>,
    views: Query<(
        EditReadOnly,
        Option<&LspSynced>,
        Has<Dirty<LspChangeElapsed>>,
    )>,
    lookup: Lookup,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let request = trigger.event().payload;
    let Ok((edit, synced, unsent)) = views.get(entity) else {
        return;
    };
    let (line, utf16_col, _, _) = edit.lsp_position_at_cell(request.line, request.col);
    if let Some(request) = BuiltLspRequest::from(LspRequestInput {
        entity,
        path: &edit.core.buffer.path,
        content_version: edit.core.content_version(),
        synced,
        unsent,
        lookup: &lookup,
        method: "textDocument/definition",
        extra: serde_json::json!({ "position": { "line": line, "character": utf16_col } }),
        kind: ReqKind::Definition,
        buffers: None,
    })
    .0
    {
        commands.spawn(request.bundle());
    }
}

fn open_command_palette(
    trigger: On<UiEvent<FileEditorCommandPaletteRequest>>,
    mut command_invocations: MessageWriter<vmux_feature::command::CommandInvocation>,
) {
    command_invocations.write(vmux_feature::command::CommandInvocation::new(
        trigger.event().page,
        "command_bar_open",
    ));
}

fn request_code_action(trigger: On<UiEvent<FileEditorCodeActionRequest>>, mut commands: Commands) {
    commands.trigger(EditorCodeActionRequest::from(trigger.event().page));
}

fn request_declaration(
    trigger: On<UiEvent<FileEditorGotoDeclarationRequest>>,
    mut commands: Commands,
) {
    commands.trigger(EditorDeclarationRequest::from(trigger.event().page));
}

fn request_type_definition(
    trigger: On<UiEvent<FileEditorGotoTypeDefinitionRequest>>,
    mut commands: Commands,
) {
    commands.trigger(EditorTypeDefinitionRequest::from(trigger.event().page));
}

fn request_implementation(
    trigger: On<UiEvent<FileEditorGotoImplementationRequest>>,
    mut commands: Commands,
) {
    commands.trigger(EditorImplementationRequest::from(trigger.event().page));
}

fn request_format_document(
    trigger: On<UiEvent<FileEditorFormatDocumentRequest>>,
    mut commands: Commands,
) {
    commands.trigger(EditorFormatDocumentRequest::from(trigger.event().page));
}

fn request_format_selection(
    trigger: On<UiEvent<FileEditorFormatSelectionRequest>>,
    mut commands: Commands,
) {
    commands.trigger(EditorFormatSelectionRequest::from(trigger.event().page));
}

fn request_rename_prompt(trigger: On<UiEvent<FileEditorRenameRequest>>, mut commands: Commands) {
    commands.trigger(EditorRenameRequest::from(trigger.event().page));
}

fn copy_selection(
    trigger: On<UiEvent<FileEditorCopyRequest>>,
    documents: Query<&crate::edit::document::Revision>,
    mut commands: Commands,
) {
    let Ok(revision) = documents.get(trigger.event().page) else {
        return;
    };
    commands.trigger(crate::host::editing::document::OperatorRequest {
        entity: trigger.event().page,
        document: Some(revision.identity),
        operator: crate::edit::command::Operator::Yank,
        target: crate::edit::command::Target::Selection,
        register: None,
    });
}

fn cut_selection(
    trigger: On<UiEvent<FileEditorCutRequest>>,
    documents: Query<&crate::edit::document::Revision>,
    mut commands: Commands,
) {
    let Ok(revision) = documents.get(trigger.event().page) else {
        return;
    };
    commands.trigger(crate::host::editing::document::OperatorRequest {
        entity: trigger.event().page,
        document: Some(revision.identity),
        operator: crate::edit::command::Operator::Delete,
        target: crate::edit::command::Target::Selection,
        register: None,
    });
}

fn paste(
    trigger: On<UiEvent<FileEditorPasteRequest>>,
    documents: Query<&crate::edit::document::Revision>,
    mut commands: Commands,
) {
    let Ok(revision) = documents.get(trigger.event().page) else {
        return;
    };
    commands.trigger(crate::host::editing::effects::PasteRequest {
        entity: trigger.event().page,
        document: Some(revision.identity),
    });
}

fn select_occurrences(
    trigger: On<UiEvent<FileEditorChangeAllOccurrencesRequest>>,
    documents: Query<&crate::edit::document::Revision>,
    mut commands: Commands,
) {
    let Ok(revision) = documents.get(trigger.event().page) else {
        return;
    };
    commands.trigger(crate::host::editing::document::SelectOccurrencesRequest {
        entity: trigger.event().page,
        document: Some(revision.identity),
    });
}

fn request_rename(
    trigger: On<UiEvent<FileRenameRequest>>,
    views: Query<SnapshotView>,
    documents: Query<OpenDocParent>,
    lookup: Lookup,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    commands.entity(entity).remove::<FileRenamePrompt>();
    commands.trigger(vmux_contract::FileUiStateWrite::from_event(
        entity,
        &FileRenameState::default(),
    ));
    let request = &trigger.event().payload;
    if request.new_name.trim().is_empty() {
        return;
    }
    let Ok(row) = views.get(entity) else {
        return;
    };
    let path = &row.editor.core.buffer.path;
    let Some(core) = lookup.document(entity, path) else {
        return;
    };
    let Some(root) = lookup.key(core.server).map(|key| key.root.clone()) else {
        return;
    };
    let (line, utf16_col, _, _) = row
        .editor
        .lsp_position_at_char(request.line, request.col as usize);
    let buffers = CapturedBuffers::from((core.server, &views, &documents)).0;
    if let Some(pending) = BuiltLspRequest::from(LspRequestInput {
        entity,
        path,
        content_version: row.editor.core.content_version(),
        synced: row.synced,
        unsent: row.unsent,
        lookup: &lookup,
        method: "textDocument/rename",
        extra: serde_json::json!({
            "position": { "line": line, "character": utf16_col },
            "newName": &request.new_name,
        }),
        kind: ReqKind::Rename { root },
        buffers: Some(buffers),
    })
    .0
    {
        commands.spawn(pending.bundle());
    }
}

fn edit_rename(
    trigger: On<UiEvent<FileRenameDraftRequest>>,
    mut prompts: Query<&mut FileRenamePrompt>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok(mut prompt) = prompts.get_mut(entity) else {
        return;
    };
    if !prompt.open {
        return;
    }
    prompt.draft.clone_from(&trigger.event().payload.draft);
    let state = FileRenameState::from(&*prompt);
    commands.trigger(vmux_contract::FileUiStateWrite::from_event(entity, &state));
}

fn dismiss_rename(trigger: On<UiEvent<FileRenameDismissRequest>>, mut commands: Commands) {
    let entity = trigger.event().page;
    commands.entity(entity).remove::<FileRenamePrompt>();
    commands.trigger(vmux_contract::FileUiStateWrite::from_event(
        entity,
        &FileRenameState::default(),
    ));
}

fn request_references(
    trigger: On<UiEvent<FileReferencesRequest>>,
    views: Query<(
        EditReadOnly,
        Option<&LspSynced>,
        Has<Dirty<LspChangeElapsed>>,
    )>,
    lookup: Lookup,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let request = trigger.event().payload;
    let Ok((edit, synced, unsent)) = views.get(entity) else {
        return;
    };
    let (line, utf16_col, _, _) = edit.lsp_position_at_cell(request.line, request.col);
    if let Some(request) = BuiltLspRequest::from(LspRequestInput {
        entity,
        path: &edit.core.buffer.path,
        content_version: edit.core.content_version(),
        synced,
        unsent,
        lookup: &lookup,
        method: "textDocument/references",
        extra: serde_json::json!({
            "position": { "line": line, "character": utf16_col },
            "context": { "includeDeclaration": true },
        }),
        kind: ReqKind::References,
        buffers: None,
    })
    .0
    {
        commands.spawn(request.bundle());
    }
}

fn request_completion(
    trigger: On<UiEvent<FileCompletionRequest>>,
    views: Query<(
        EditReadOnly,
        Option<&LspSynced>,
        Has<Dirty<LspChangeElapsed>>,
    )>,
    vaults: Query<&vmux_contract::knowledge::LiveKnowledgeVault>,
    lookup: Lookup,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let request = trigger.event().payload;
    let Ok((edit, synced, unsent)) = views.get(entity) else {
        return;
    };
    if let Some(vault) = vaults.iter().next().filter(|vault| vault.loaded)
        && edit.core.buffer.path.starts_with(&vault.root)
        && ParsedNote::supports(&edit.core.buffer.path)
        && let Some((line, replace_from_col, prefix)) = crate::host::edit::buffer::WikiPrefix::from(
            (edit.core.buffer, edit.core.primary().head),
        )
        .0
    {
        commands.trigger(vmux_contract::knowledge::KnowledgeCompletionRequest {
            entity,
            path: edit.core.buffer.path.clone(),
            prefix,
            limit: 32,
            replace_from_col,
            line,
        });
        return;
    }
    let (line, utf16_col, char_col, line_text) =
        edit.lsp_position_at_cell(request.line, request.col);
    if let Some(request) = BuiltLspRequest::from(LspRequestInput {
        entity,
        path: &edit.core.buffer.path,
        content_version: edit.core.content_version(),
        synced,
        unsent,
        lookup: &lookup,
        method: "textDocument/completion",
        extra: serde_json::json!({ "position": { "line": line, "character": utf16_col } }),
        kind: ReqKind::Completion {
            line,
            replace_from_col: EditReadOnlyItem::word_start_col(&line_text, char_col),
        },
        buffers: None,
    })
    .0
    {
        commands.spawn(request.bundle());
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct LspEditFlushDue;

fn on_flush_deadline(trigger: On<DeadlineReached<LspChangeElapsed>>, mut commands: Commands) {
    commands.entity(trigger.entity).try_insert(LspEditFlushDue);
}

fn flush_lsp_changes(
    real_time: Option<Res<Time<Real>>>,
    virtual_time: Option<Res<Time>>,
    clock: Option<Res<Clock>>,
    mut views: Populated<
        '_,
        '_,
        (
            Entity,
            &'static FileView,
            EditReadOnly,
            Option<&'static mut LspChangeElapsed>,
            Has<Deadline<LspChangeElapsed>>,
            Has<LspEditFlushDue>,
        ),
        With<Dirty<LspChangeElapsed>>,
    >,
    mut lsp_changes: Option<MessageWriter<vmux_lsp::ChangeDocument>>,
    mut commands: Commands,
) {
    const FLUSH_DELAY: Duration = Duration::from_millis(150);
    let delta = real_time
        .as_deref()
        .map(Time::delta)
        .or_else(|| virtual_time.as_deref().map(Time::delta))
        .unwrap_or_default();
    for (entity, view, edit, elapsed, has_deadline, flush_due) in &mut views {
        let (current, insert_elapsed) = match elapsed {
            Some(mut elapsed) => {
                elapsed.0 += delta;
                (elapsed.0, false)
            }
            None => (delta, true),
        };
        if current < FLUSH_DELAY && !flush_due {
            if insert_elapsed {
                commands.entity(entity).insert(LspChangeElapsed(current));
            }
            if !has_deadline && let Some(clock) = clock.as_deref() {
                commands
                    .entity(entity)
                    .insert(Deadline::<LspChangeElapsed>::after(
                        clock,
                        FLUSH_DELAY.saturating_sub(current),
                    ));
            }
            continue;
        }
        if let Some(lsp_changes) = lsp_changes.as_mut() {
            lsp_changes.write(vmux_lsp::ChangeDocument {
                owner: entity,
                path: view.path.clone(),
                text: edit.core.buffer.rope.to_string(),
                revision: Some(edit.core.content_version()),
            });
        }
        commands.entity(entity).remove::<(
            Dirty<LspChangeElapsed>,
            LspChangeElapsed,
            LspEditFlushDue,
            Deadline<LspChangeElapsed>,
        )>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::component::StorageType;

    #[test]
    fn lsp_edit_flush_due_uses_sparse_set_storage() {
        let mut world = World::new();
        let id = world.register_component::<LspEditFlushDue>();
        assert_eq!(
            world.components().get_info(id).unwrap().storage_type(),
            StorageType::SparseSet
        );
    }
}

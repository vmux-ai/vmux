use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_cef::prelude::Browsers;

use super::{
    EditorCodeActionRequest, EditorCompletionRequest, EditorDeclarationRequest,
    EditorDefinitionRequest, EditorFormatDocumentRequest, EditorFormatSelectionRequest,
    EditorHoverRequest, EditorImplementationRequest, EditorReferencesRequest, EditorRenameRequest,
    EditorTypeDefinitionRequest, FileRenamePrompt, WikiCompletionRequest,
};
use crate::host::editor::{EditReadOnly, EditReadOnlyItem};
use crate::host::markdown::ParsedNote;

pub(super) struct QueriesPlugin;

impl Plugin for QueriesPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(hover)
            .add_observer(definition)
            .add_observer(references)
            .add_observer(rename)
            .add_observer(completion)
            .add_observer(declaration)
            .add_observer(type_definition)
            .add_observer(implementation)
            .add_observer(format_document)
            .add_observer(format_selection)
            .add_observer(code_action)
            .add_observer(wiki_completion)
            .add_observer(apply_knowledge_completion);
    }
}

fn hover(
    trigger: On<EditorHoverRequest>,
    views: Query<EditReadOnly>,
    manager: crate::lsp::manager::LspManager<'_, '_>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(edit) = views.get(entity) else {
        return;
    };
    let (line, utf16_col, char_col, _) = edit.caret_lsp_position();
    let request = manager.hover(
        entity,
        &edit.core.buffer.path,
        line,
        utf16_col,
        char_col as u32,
    );
    if let Some(request) = request {
        commands.spawn(request.bundle());
    }
}

fn definition(
    trigger: On<EditorDefinitionRequest>,
    views: Query<EditReadOnly>,
    manager: crate::lsp::manager::LspManager<'_, '_>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(edit) = views.get(entity) else {
        return;
    };
    let (line, utf16_col, _, _) = edit.caret_lsp_position();
    let request = manager.definition(entity, &edit.core.buffer.path, line, utf16_col);
    if let Some(request) = request {
        commands.spawn(request.bundle());
    }
}

fn references(
    trigger: On<EditorReferencesRequest>,
    views: Query<EditReadOnly>,
    manager: crate::lsp::manager::LspManager<'_, '_>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(edit) = views.get(entity) else {
        return;
    };
    let (line, utf16_col, _, _) = edit.caret_lsp_position();
    let request = manager.references(entity, &edit.core.buffer.path, line, utf16_col);
    if let Some(request) = request {
        commands.spawn(request.bundle());
    }
}

fn rename(
    trigger: On<EditorRenameRequest>,
    views: Query<EditReadOnly, With<crate::host::editor::FileView>>,
    browsers: Option<NonSend<Browsers>>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(edit) = views.get(entity) else {
        return;
    };
    let (line, _, char_col, line_text) = edit.caret_lsp_position();
    let current = EditReadOnlyItem::word_at(&line_text, char_col);
    if current.is_empty()
        || !browsers
            .as_deref()
            .is_some_and(|browsers| browsers.can_emit_to(&entity))
    {
        return;
    }
    let prompt = FileRenamePrompt {
        open: true,
        line,
        col: char_col as u32,
        current: current.clone(),
        draft: current,
    };
    let state = vmux_contract::event::FileRenameState::from(&prompt);
    commands.entity(entity).insert(prompt);
    commands.trigger(vmux_contract::FileUiStateWrite::from_event(entity, &state));
    commands.trigger(crate::host::feedback::ClearEditFailure(entity));
}

fn completion(
    trigger: On<EditorCompletionRequest>,
    views: Query<EditReadOnly>,
    manager: crate::lsp::manager::LspManager<'_, '_>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(edit) = views.get(entity) else {
        return;
    };
    let (line, utf16_col, char_col, line_text) = edit.caret_lsp_position();
    let request = manager.completion(
        entity,
        &edit.core.buffer.path,
        line,
        utf16_col,
        EditReadOnlyItem::word_start_col(&line_text, char_col),
    );
    if let Some(request) = request {
        commands.spawn(request.bundle());
    }
}

fn declaration(
    trigger: On<EditorDeclarationRequest>,
    views: Query<EditReadOnly>,
    manager: crate::lsp::manager::LspManager<'_, '_>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(edit) = views.get(entity) else {
        return;
    };
    let (line, utf16_col, _, _) = edit.caret_lsp_position();
    let request = manager.declaration(entity, &edit.core.buffer.path, line, utf16_col);
    if let Some(request) = request {
        commands.spawn(request.bundle());
    }
}

fn type_definition(
    trigger: On<EditorTypeDefinitionRequest>,
    views: Query<EditReadOnly>,
    manager: crate::lsp::manager::LspManager<'_, '_>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(edit) = views.get(entity) else {
        return;
    };
    let (line, utf16_col, _, _) = edit.caret_lsp_position();
    let request = manager.type_definition(entity, &edit.core.buffer.path, line, utf16_col);
    if let Some(request) = request {
        commands.spawn(request.bundle());
    }
}

fn implementation(
    trigger: On<EditorImplementationRequest>,
    views: Query<EditReadOnly>,
    manager: crate::lsp::manager::LspManager<'_, '_>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(edit) = views.get(entity) else {
        return;
    };
    let (line, utf16_col, _, _) = edit.caret_lsp_position();
    let request = manager.implementation(entity, &edit.core.buffer.path, line, utf16_col);
    if let Some(request) = request {
        commands.spawn(request.bundle());
    }
}

fn format_document(
    trigger: On<EditorFormatDocumentRequest>,
    views: Query<EditReadOnly>,
    manager: crate::lsp::manager::LspManager<'_, '_>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(edit) = views.get(entity) else {
        return;
    };
    if let Some(request) = manager.format_document(entity, &edit.core.buffer.path) {
        commands.spawn(request.bundle());
    }
}

fn format_selection(
    trigger: On<EditorFormatSelectionRequest>,
    views: Query<EditReadOnly>,
    manager: crate::lsp::manager::LspManager<'_, '_>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(edit) = views.get(entity) else {
        return;
    };
    let (from, to) = edit.core.selected_lines();
    if let Some(request) = manager.format_range(entity, &edit.core.buffer.path, from, to) {
        commands.spawn(request.bundle());
    }
}

fn code_action(
    trigger: On<EditorCodeActionRequest>,
    views: Query<EditReadOnly>,
    mut requests: MessageWriter<crate::lsp::manager::LspCodeActionRequest>,
) {
    let entity = trigger.event_target();
    let Ok(edit) = views.get(entity) else {
        return;
    };
    let (from_line, to_line) = edit.core.selected_lines();
    requests.write(crate::lsp::manager::LspCodeActionRequest {
        entity,
        path: edit.core.buffer.path.clone(),
        from_line,
        to_line,
    });
}

fn wiki_completion(
    trigger: On<WikiCompletionRequest>,
    views: Query<EditReadOnly>,
    vaults: Query<&vmux_contract::knowledge::LiveKnowledgeVault>,
    mut commands: Commands,
) {
    let Some(vault) = vaults.iter().next().filter(|vault| vault.loaded) else {
        return;
    };
    let entity = trigger.event_target();
    let Ok(edit) = views.get(entity) else {
        return;
    };
    if !edit.core.buffer.path.starts_with(&vault.root)
        || !ParsedNote::supports(&edit.core.buffer.path)
    {
        return;
    }
    let Some((line, replace_from_col, prefix)) =
        crate::host::edit::buffer::WikiPrefix::from((edit.core.buffer, edit.core.primary().head)).0
    else {
        return;
    };
    commands.trigger(vmux_contract::knowledge::KnowledgeCompletionRequest {
        entity,
        path: edit.core.buffer.path.clone(),
        prefix,
        limit: 32,
        replace_from_col,
        line,
    });
}

fn apply_knowledge_completion(
    trigger: On<vmux_contract::knowledge::KnowledgeCompletionResponse>,
    mut commands: Commands,
) {
    let response = trigger.event();
    commands.trigger(crate::host::panel::CompletionResult::from_knowledge(
        trigger.event_target(),
        response.entries.clone(),
        response.replace_from_col,
        response.line,
    ));
}

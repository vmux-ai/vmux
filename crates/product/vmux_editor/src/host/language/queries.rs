use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_cef::prelude::Browsers;
use vmux_contract::event::{CompletionItem, FileRenameState};
use vmux_contract::knowledge::{
    KnowledgeCompletionRequest, KnowledgeCompletionResponse, LiveKnowledgeVault,
};
use vmux_ecs::Dirty;
use vmux_lsp::Lookup;

use super::{
    EditorCodeActionRequest, EditorCompletionRequest, EditorDeclarationRequest,
    EditorDefinitionRequest, EditorFormatDocumentRequest, EditorFormatSelectionRequest,
    EditorHoverRequest, EditorImplementationRequest, EditorReferencesRequest, EditorRenameRequest,
    EditorTypeDefinitionRequest, FileRenamePrompt, IdentifierSpan, LspChangeElapsed, LspPosition,
    WikiCompletionRequest, WordStartCol,
};
use crate::host::edit::buffer::WikiPrefix;
use crate::host::edit::core::{PrimarySelection, SelectedLines};
use crate::host::editor::{EditReadOnly, FileView};
use crate::host::feedback::ClearEditFailure;
use crate::host::markdown::ParsedNote;
use crate::host::panel::CompletionResult;
use crate::lsp::manager::{
    BuiltLspRequest, LspCodeActionRequest, LspLine, LspRequestInput, LspSynced, ReqKind,
};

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
    views: Query<(
        EditReadOnly,
        Option<&LspSynced>,
        Has<Dirty<LspChangeElapsed>>,
    )>,
    lookup: Lookup,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((edit, synced, unsent)) = views.get(entity) else {
        return;
    };
    let pos = LspPosition::from(&edit);
    if let Some(request) = BuiltLspRequest::from(LspRequestInput {
        entity,
        path: &edit.core.buffer.path,
        content_version: edit.core.content_version(),
        synced,
        unsent,
        lookup: &lookup,
        method: "textDocument/hover",
        extra: serde_json::json!({ "position": { "line": pos.line, "character": pos.utf16_col } }),
        kind: ReqKind::Hover {
            line: pos.line,
            col: pos.char_col as u32,
        },
        buffers: None,
    })
    .0
    {
        commands.spawn(request.bundle());
    }
}

fn definition(
    trigger: On<EditorDefinitionRequest>,
    views: Query<(
        EditReadOnly,
        Option<&LspSynced>,
        Has<Dirty<LspChangeElapsed>>,
    )>,
    lookup: Lookup,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((edit, synced, unsent)) = views.get(entity) else {
        return;
    };
    let pos = LspPosition::from(&edit);
    if let Some(request) = BuiltLspRequest::from(LspRequestInput {
        entity,
        path: &edit.core.buffer.path,
        content_version: edit.core.content_version(),
        synced,
        unsent,
        lookup: &lookup,
        method: "textDocument/definition",
        extra: serde_json::json!({ "position": { "line": pos.line, "character": pos.utf16_col } }),
        kind: ReqKind::Definition,
        buffers: None,
    })
    .0
    {
        commands.spawn(request.bundle());
    }
}

fn references(
    trigger: On<EditorReferencesRequest>,
    views: Query<(
        EditReadOnly,
        Option<&LspSynced>,
        Has<Dirty<LspChangeElapsed>>,
    )>,
    lookup: Lookup,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((edit, synced, unsent)) = views.get(entity) else {
        return;
    };
    let pos = LspPosition::from(&edit);
    if let Some(request) = BuiltLspRequest::from(LspRequestInput {
        entity,
        path: &edit.core.buffer.path,
        content_version: edit.core.content_version(),
        synced,
        unsent,
        lookup: &lookup,
        method: "textDocument/references",
        extra: serde_json::json!({
            "position": { "line": pos.line, "character": pos.utf16_col },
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

fn rename(
    trigger: On<EditorRenameRequest>,
    views: Query<EditReadOnly, With<FileView>>,
    browsers: Option<NonSend<Browsers>>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(edit) = views.get(entity) else {
        return;
    };
    let pos = LspPosition::from(&edit);
    let IdentifierSpan(start, end) = IdentifierSpan::from((pos.line_text.as_str(), pos.char_col));
    let current: String = pos
        .line_text
        .chars()
        .skip(start)
        .take(end - start)
        .collect();
    if current.is_empty()
        || !browsers
            .as_deref()
            .is_some_and(|browsers| browsers.can_emit_to(&entity))
    {
        return;
    }
    let prompt = FileRenamePrompt {
        open: true,
        line: pos.line,
        col: pos.char_col as u32,
        current: current.clone(),
        draft: current,
    };
    let state = FileRenameState::from(&prompt);
    commands.entity(entity).insert(prompt);
    commands.trigger(vmux_contract::FileUiStateWrite::from_event(entity, &state));
    commands.trigger(ClearEditFailure(entity));
}

fn completion(
    trigger: On<EditorCompletionRequest>,
    views: Query<(
        EditReadOnly,
        Option<&LspSynced>,
        Has<Dirty<LspChangeElapsed>>,
    )>,
    lookup: Lookup,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((edit, synced, unsent)) = views.get(entity) else {
        return;
    };
    let pos = LspPosition::from(&edit);
    if let Some(request) = BuiltLspRequest::from(LspRequestInput {
        entity,
        path: &edit.core.buffer.path,
        content_version: edit.core.content_version(),
        synced,
        unsent,
        lookup: &lookup,
        method: "textDocument/completion",
        extra: serde_json::json!({ "position": { "line": pos.line, "character": pos.utf16_col } }),
        kind: ReqKind::Completion {
            line: pos.line,
            replace_from_col: WordStartCol::from((pos.line_text.as_str(), pos.char_col)).0,
        },
        buffers: None,
    })
    .0
    {
        commands.spawn(request.bundle());
    }
}

fn declaration(
    trigger: On<EditorDeclarationRequest>,
    views: Query<(
        EditReadOnly,
        Option<&LspSynced>,
        Has<Dirty<LspChangeElapsed>>,
    )>,
    lookup: Lookup,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((edit, synced, unsent)) = views.get(entity) else {
        return;
    };
    let pos = LspPosition::from(&edit);
    if let Some(request) = BuiltLspRequest::from(LspRequestInput {
        entity,
        path: &edit.core.buffer.path,
        content_version: edit.core.content_version(),
        synced,
        unsent,
        lookup: &lookup,
        method: "textDocument/declaration",
        extra: serde_json::json!({ "position": { "line": pos.line, "character": pos.utf16_col } }),
        kind: ReqKind::Definition,
        buffers: None,
    })
    .0
    {
        commands.spawn(request.bundle());
    }
}

fn type_definition(
    trigger: On<EditorTypeDefinitionRequest>,
    views: Query<(
        EditReadOnly,
        Option<&LspSynced>,
        Has<Dirty<LspChangeElapsed>>,
    )>,
    lookup: Lookup,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((edit, synced, unsent)) = views.get(entity) else {
        return;
    };
    let pos = LspPosition::from(&edit);
    if let Some(request) = BuiltLspRequest::from(LspRequestInput {
        entity,
        path: &edit.core.buffer.path,
        content_version: edit.core.content_version(),
        synced,
        unsent,
        lookup: &lookup,
        method: "textDocument/typeDefinition",
        extra: serde_json::json!({ "position": { "line": pos.line, "character": pos.utf16_col } }),
        kind: ReqKind::Definition,
        buffers: None,
    })
    .0
    {
        commands.spawn(request.bundle());
    }
}

fn implementation(
    trigger: On<EditorImplementationRequest>,
    views: Query<(
        EditReadOnly,
        Option<&LspSynced>,
        Has<Dirty<LspChangeElapsed>>,
    )>,
    lookup: Lookup,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((edit, synced, unsent)) = views.get(entity) else {
        return;
    };
    let pos = LspPosition::from(&edit);
    if let Some(request) = BuiltLspRequest::from(LspRequestInput {
        entity,
        path: &edit.core.buffer.path,
        content_version: edit.core.content_version(),
        synced,
        unsent,
        lookup: &lookup,
        method: "textDocument/implementation",
        extra: serde_json::json!({ "position": { "line": pos.line, "character": pos.utf16_col } }),
        kind: ReqKind::Definition,
        buffers: None,
    })
    .0
    {
        commands.spawn(request.bundle());
    }
}

fn format_document(
    trigger: On<EditorFormatDocumentRequest>,
    views: Query<(
        EditReadOnly,
        Option<&LspSynced>,
        Has<Dirty<LspChangeElapsed>>,
    )>,
    lookup: Lookup,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((edit, synced, unsent)) = views.get(entity) else {
        return;
    };
    let Some(root) = lookup
        .key_for(entity, &edit.core.buffer.path)
        .map(|key| key.root.clone())
    else {
        return;
    };
    if let Some(request) = BuiltLspRequest::from(LspRequestInput {
        entity,
        path: &edit.core.buffer.path,
        content_version: edit.core.content_version(),
        synced,
        unsent,
        lookup: &lookup,
        method: "textDocument/formatting",
        extra: serde_json::json!({ "options": { "tabSize": 4, "insertSpaces": true } }),
        kind: ReqKind::Formatting {
            path: edit.core.buffer.path.clone(),
            root,
        },
        buffers: None,
    })
    .0
    {
        commands.spawn(request.bundle());
    }
}

fn format_selection(
    trigger: On<EditorFormatSelectionRequest>,
    views: Query<(
        EditReadOnly,
        Option<&LspSynced>,
        Has<Dirty<LspChangeElapsed>>,
    )>,
    lookup: Lookup,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((edit, synced, unsent)) = views.get(entity) else {
        return;
    };
    let Some(root) = lookup
        .key_for(entity, &edit.core.buffer.path)
        .map(|key| key.root.clone())
    else {
        return;
    };
    let SelectedLines(from, to) = SelectedLines::from((edit.core.buffer, edit.core.carets));
    let end_col = LspLine::from_rope(&edit.core.buffer.rope, to).utf16_col(u32::MAX);
    if let Some(request) = BuiltLspRequest::from(LspRequestInput {
        entity,
        path: &edit.core.buffer.path,
        content_version: edit.core.content_version(),
        synced,
        unsent,
        lookup: &lookup,
        method: "textDocument/rangeFormatting",
        extra: serde_json::json!({
            "options": { "tabSize": 4, "insertSpaces": true },
            "range": {
                "start": { "line": from, "character": 0 },
                "end": { "line": to, "character": end_col },
            },
        }),
        kind: ReqKind::Formatting {
            path: edit.core.buffer.path.clone(),
            root,
        },
        buffers: None,
    })
    .0
    {
        commands.spawn(request.bundle());
    }
}

fn code_action(
    trigger: On<EditorCodeActionRequest>,
    views: Query<EditReadOnly>,
    mut requests: MessageWriter<LspCodeActionRequest>,
) {
    let entity = trigger.event_target();
    let Ok(edit) = views.get(entity) else {
        return;
    };
    let SelectedLines(from_line, to_line) =
        SelectedLines::from((edit.core.buffer, edit.core.carets));
    requests.write(LspCodeActionRequest {
        entity,
        path: edit.core.buffer.path.clone(),
        from_line,
        to_line,
    });
}

fn wiki_completion(
    trigger: On<WikiCompletionRequest>,
    views: Query<EditReadOnly>,
    vaults: Query<&LiveKnowledgeVault>,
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
    let Some((line, replace_from_col, prefix)) = WikiPrefix::from((
        edit.core.buffer,
        PrimarySelection::from(edit.core.carets).0.head,
    ))
    .0
    else {
        return;
    };
    commands.trigger(KnowledgeCompletionRequest {
        entity,
        path: edit.core.buffer.path.clone(),
        prefix,
        limit: 32,
        replace_from_col,
        line,
    });
}

fn apply_knowledge_completion(trigger: On<KnowledgeCompletionResponse>, mut commands: Commands) {
    let response = trigger.event();
    let mut items = Vec::with_capacity(response.entries.len());
    for (title, relative) in &response.entries {
        items.push(CompletionItem {
            label: title.clone(),
            insert_text: format!("{title}]]"),
            detail: relative.clone(),
            kind: "knowledge".to_string(),
        });
    }
    commands.trigger(CompletionResult::new(
        trigger.event_target(),
        items,
        response.replace_from_col,
        response.line,
    ));
}

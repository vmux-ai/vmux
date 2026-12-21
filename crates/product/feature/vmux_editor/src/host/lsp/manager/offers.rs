use crate::host::editor::EditReadOnly;
use std::path::Path;
use vmux_ecs::UiEvent;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use lsp_types::{HoverContents, MarkedString};
use vmux_ecs::FileUiStateWrite;
use vmux_ecs::event::{
    FileCodeActionDismissRequest, FileCodeActionMoveRequest, FileCodeActionPick, FileCodeActions,
    HoverBlock,
};

use super::{
    CodeActionSelection, GuardedOffer, LspManager, LspPendingRequest, LspRequestOperation,
    LspRequestedEdit, OfferedCodeActions, ReqKind,
};
use crate::host::highlight::Highlighter;

pub(super) struct CodeActionsPlugin;

impl Plugin for CodeActionsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(move_code_action)
            .add_observer(file_code_action_pick)
            .add_observer(dismiss_code_actions)
            .add_observer(offer);
    }
}

impl LspManager<'_, '_> {
    pub(crate) fn implementation(
        &self,
        entity: Entity,
        path: &Path,
        line: u32,
        utf16_col: u32,
    ) -> Option<LspPendingRequest> {
        self.goto(entity, path, "textDocument/implementation", line, utf16_col)
    }

    pub(super) fn goto(
        &self,
        entity: Entity,
        path: &Path,
        method: &str,
        line: u32,
        utf16_col: u32,
    ) -> Option<LspPendingRequest> {
        self.send_doc_request(
            entity,
            path,
            method,
            line,
            utf16_col,
            serde_json::json!({}),
            ReqKind::Definition,
        )
    }

    pub(crate) fn references(
        &self,
        entity: Entity,
        path: &Path,
        line: u32,
        utf16_col: u32,
    ) -> Option<LspPendingRequest> {
        self.send_doc_request(
            entity,
            path,
            "textDocument/references",
            line,
            utf16_col,
            serde_json::json!({ "context": { "includeDeclaration": true } }),
            ReqKind::References,
        )
    }

    pub(crate) fn code_actions(
        &self,
        entity: Entity,
        path: &Path,
        from_line: u32,
        to_line: u32,
        diagnostics: &[lsp_types::Diagnostic],
    ) -> Option<LspPendingRequest> {
        let overlapping: Vec<&lsp_types::Diagnostic> = diagnostics
            .iter()
            .filter(|d| d.range.start.line <= to_line && d.range.end.line >= from_line)
            .collect();
        let end_col = self.line_len_utf16(entity, path, to_line);
        self.send_doc_request_at(
            entity,
            path,
            "textDocument/codeAction",
            serde_json::json!({
                "range": {
                    "start": { "line": from_line, "character": 0 },
                    "end": { "line": to_line, "character": end_col },
                },
                "context": { "diagnostics": overlapping },
            }),
            ReqKind::CodeAction,
        )
    }

    pub(crate) fn folding_range(&self, entity: Entity, path: &Path) -> Option<LspPendingRequest> {
        let key = self.document_key_for(entity, path)?;
        let uri = LspManager::uri_for(path)?;
        let client = self.client(key)?;
        if !vmux_lsp::TransportClient(client).provides("textDocument/foldingRange") {
            return None;
        }
        let params = serde_json::json!({ "textDocument": { "uri": uri } });
        let stamp = self.request_stamp(entity, path)?;
        let request = self
            .lookup
            .request(entity, path, "textDocument/foldingRange", params)?;
        Some(LspPendingRequest {
            request,
            projection: LspRequestOperation {
                target: entity,
                kind: ReqKind::Folding {
                    path: path.to_path_buf(),
                },
                stamp,
            },
            buffers: None,
        })
    }
}

pub(super) struct HoverMarkdown<'a> {
    pub(super) text: &'a str,
    pub(super) dark: bool,
}

impl HoverMarkdown<'_> {
    pub(super) fn hover_contents_to_string(c: HoverContents) -> String {
        let marked = |m: MarkedString| match m {
            MarkedString::String(s) => s,
            MarkedString::LanguageString(ls) => {
                format!("```{}\n{}\n```", ls.language, ls.value)
            }
        };
        match c {
            HoverContents::Scalar(m) => marked(m),
            HoverContents::Array(items) => items
                .into_iter()
                .map(marked)
                .collect::<Vec<_>>()
                .join("\n\n"),
            HoverContents::Markup(mc) => mc.value,
        }
    }

    pub(super) fn parse_hover(value: &serde_json::Value, dark: bool) -> Vec<HoverBlock> {
        let Some(result) = value.get("result") else {
            return Vec::new();
        };
        if result.is_null() {
            return Vec::new();
        }
        let md = serde_json::from_value::<lsp_types::Hover>(result.clone())
            .map(|h| Self::hover_contents_to_string(h.contents))
            .unwrap_or_default();
        Vec::from(HoverMarkdown { text: &md, dark })
    }
}

impl From<HoverMarkdown<'_>> for Vec<HoverBlock> {
    fn from(hover: HoverMarkdown<'_>) -> Self {
        let document = vmux_markdown::MarkdownParser::parse_prose(hover.text);
        let mut blocks = Vec::new();
        let mut prose = String::new();
        for positioned in document.blocks {
            match positioned.block {
                vmux_markdown::Block::CodeBlock(code) => {
                    let trimmed = prose.trim();
                    if !trimmed.is_empty() {
                        blocks.push(HoverBlock {
                            code: false,
                            text: trimmed.to_string(),
                            lines: Vec::new(),
                        });
                    }
                    prose.clear();
                    let lang = code.lang.split_whitespace().next().unwrap_or_default();
                    blocks.push(HoverBlock {
                        code: true,
                        text: String::new(),
                        lines: Highlighter::snippet(&code.code, lang, hover.dark),
                    });
                }
                _ => {
                    if !prose.is_empty() {
                        prose.push('\n');
                    }
                    prose.push_str(positioned.source.trim_end());
                }
            }
        }
        let trimmed = prose.trim();
        if !trimmed.is_empty() {
            blocks.push(HoverBlock {
                code: false,
                text: trimmed.to_string(),
                lines: Vec::new(),
            });
        }
        blocks
    }
}

fn offer(mut request: On<GuardedOffer>, manager: LspManager, mut commands: Commands) {
    if !manager.origin_current(&request.origin) {
        return;
    }
    let origin = request.origin;
    let actions = std::mem::take(&mut request.event_mut().actions);
    commands.entity(origin.owner).insert((
        OfferedCodeActions(actions, origin),
        CodeActionSelection::default(),
    ));
}

fn move_code_action(
    trigger: On<UiEvent<FileCodeActionMoveRequest>>,
    mut menus: Query<(&OfferedCodeActions, &mut CodeActionSelection)>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok((actions, mut selection)) = menus.get_mut(entity) else {
        return;
    };
    let len = actions.0.len();
    if len == 0 {
        return;
    }
    let delta = if trigger.event().payload.next { 1 } else { -1 };
    let next = selection.0 as i64 + delta;
    selection.0 = next.rem_euclid(len as i64) as usize;
    let mut titles = Vec::with_capacity(len);
    for action in &actions.0 {
        let title = match action {
            lsp_types::CodeActionOrCommand::Command(command) => command.title.clone(),
            lsp_types::CodeActionOrCommand::CodeAction(action) => action.title.clone(),
        };
        titles.push(title);
    }
    commands.trigger(FileUiStateWrite::from_event(
        entity,
        &FileCodeActions {
            titles,
            selected: selection.0 as u32,
        },
    ));
}

fn file_code_action_pick(
    trigger: On<UiEvent<FileCodeActionPick>>,
    views: Query<(EditReadOnly, &OfferedCodeActions)>,
    manager: LspManager,
    mut edits: MessageWriter<LspRequestedEdit>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    commands.trigger(FileUiStateWrite::from_event(
        entity,
        &FileCodeActions {
            titles: Vec::new(),
            selected: 0,
        },
    ));
    commands
        .entity(entity)
        .remove::<(OfferedCodeActions, CodeActionSelection)>();
    let Ok((editor, actions)) = views.get(entity) else {
        return;
    };
    if !manager.origin_current(&actions.1) {
        return;
    }
    let Some(action) = actions
        .0
        .get(trigger.event().payload.index as usize)
        .cloned()
    else {
        return;
    };
    let path = &editor.core.buffer.path;
    let Some(key) = manager.document_key_for(entity, path) else {
        return;
    };
    let root = key.root.clone();
    let (command, edit) = match action {
        lsp_types::CodeActionOrCommand::Command(command) => (Some(command), None),
        lsp_types::CodeActionOrCommand::CodeAction(action) => (action.command, action.edit),
    };
    if let Some(edit) = edit {
        edits.write(LspRequestedEdit {
            entity,
            root,
            result: Ok(edit),
            origin: Some(actions.1),
        });
    }
    if let Some(command) = command
        && let Some(client) = manager.client(key)
    {
        let _response = vmux_lsp::TransportClient(client).request(
            "workspace/executeCommand",
            serde_json::json!({
                "command": command.command,
                "arguments": command.arguments.unwrap_or_default(),
            }),
        );
    }
}

fn dismiss_code_actions(
    trigger: On<UiEvent<FileCodeActionDismissRequest>>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    commands.trigger(FileUiStateWrite::from_event(
        entity,
        &FileCodeActions {
            titles: Vec::new(),
            selected: 0,
        },
    ));
    commands
        .entity(entity)
        .remove::<(OfferedCodeActions, CodeActionSelection)>();
}

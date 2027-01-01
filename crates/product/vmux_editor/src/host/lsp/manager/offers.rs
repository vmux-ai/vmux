use std::mem;

use crate::host::editor::{EditReadOnly, FileView};
use crate::host::explorer::OutlineRows;
use crate::host::feedback::EditFailure;
use crate::host::highlight::{HighlightScheme, HighlightedSnippet};
use crate::host::panel::{CompletionResult, ReferencesResult};
use vmux_cef::prelude::{Browsers, can_emit_to};
use vmux_ecs::UiEvent;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::FileUiStateWrite;
use vmux_contract::event::{
    FileCodeActionDismissRequest, FileCodeActionMoveRequest, FileCodeActionPick, FileCodeActions,
    FileHover, FileHoverState, HoverBlock, OutlineEvent,
};
use vmux_lsp::Lookup;
use vmux_lsp::lsp_types::{self, HoverContents, MarkedString};

use super::dispatch::{LspResponseDecoder, LspResponseReady};
use super::lines::LspReferencesParser;
use super::{
    CodeActionSelection, GuardedOffer, GuardedResponse, LspRequestedEdit, OfferedCodeActions,
    OriginCurrent, ReqKind,
};

pub(super) struct CodeActionsPlugin;

impl Plugin for CodeActionsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(project_ui_response)
            .add_observer(move_code_action)
            .add_observer(file_code_action_pick)
            .add_observer(dismiss_code_actions)
            .add_observer(offer);
    }
}

fn project_ui_response(
    trigger: On<LspResponseReady>,
    schemes: Query<&HighlightScheme>,
    browsers: NonSend<Browsers>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let ready = can_emit_to(&browsers, &event.target);
    let dark = schemes.iter().next().is_none_or(|scheme| scheme.dark);
    let origin = event.origin;
    match &event.kind {
        ReqKind::Hover { line, col } if ready => {
            let blocks = ParsedHover::from((&event.value, dark)).0;
            if !blocks.is_empty() {
                let hover = FileHoverState {
                    value: Some(FileHover {
                        line: *line,
                        col: *col,
                        blocks,
                    }),
                };
                let write = FileUiStateWrite::from_event(event.target, &hover);
                commands.queue(GuardedResponse {
                    origin,
                    event: write,
                });
            }
        }
        ReqKind::CodeAction => {
            let offered = serde_json::from_value::<Vec<lsp_types::CodeActionOrCommand>>(
                event.value.get("result").cloned().unwrap_or_default(),
            )
            .unwrap_or_default();
            let titles: Vec<String> = offered
                .iter()
                .map(|item| match item {
                    lsp_types::CodeActionOrCommand::Command(c) => c.title.clone(),
                    lsp_types::CodeActionOrCommand::CodeAction(a) => a.title.clone(),
                })
                .collect();
            commands.queue(GuardedOffer {
                origin,
                actions: offered,
            });
            if !ready {
                return;
            }
            if titles.is_empty() {
                let event = EditFailure {
                    target: event.target,
                    reason: "no code actions here".into(),
                };
                commands.queue(GuardedResponse { origin, event });
            } else {
                let event = FileUiStateWrite::from_event(
                    event.target,
                    &FileCodeActions {
                        titles,
                        selected: 0,
                    },
                );
                commands.queue(GuardedResponse { origin, event });
            }
        }
        ReqKind::References => {
            let items = Vec::from(LspReferencesParser(&event.value));
            let event = ReferencesResult {
                entity: event.target,
                items,
                origin: Some(origin),
            };
            commands.queue(GuardedResponse { origin, event });
        }
        ReqKind::Completion {
            line,
            replace_from_col,
        } => {
            let items = Vec::from(LspResponseDecoder(&event.value));
            let event = CompletionResult {
                entity: event.target,
                items,
                replace_from_col: *replace_from_col,
                line: *line,
                origin: Some(origin),
            };
            commands.queue(GuardedResponse { origin, event });
        }
        ReqKind::DocumentSymbol if ready => {
            let result = event
                .value
                .get("result")
                .unwrap_or(&serde_json::Value::Null);
            let items = Vec::from(OutlineRows::from(result));
            let write = FileUiStateWrite::from_event(event.target, &OutlineEvent { items });
            commands.queue(GuardedResponse {
                origin,
                event: write,
            });
        }
        _ => {}
    }
}

pub(super) struct HoverMarkdown<'a> {
    pub(super) text: &'a str,
    pub(super) dark: bool,
}

pub(super) struct HoverContentsText(pub(super) String);

impl From<HoverContents> for HoverContentsText {
    fn from(contents: HoverContents) -> Self {
        let marked = |m: MarkedString| match m {
            MarkedString::String(s) => s,
            MarkedString::LanguageString(ls) => {
                format!("```{}\n{}\n```", ls.language, ls.value)
            }
        };
        Self(match contents {
            HoverContents::Scalar(m) => marked(m),
            HoverContents::Array(items) => items
                .into_iter()
                .map(marked)
                .collect::<Vec<_>>()
                .join("\n\n"),
            HoverContents::Markup(mc) => mc.value,
        })
    }
}

struct ParsedHover(Vec<HoverBlock>);

impl From<(&serde_json::Value, bool)> for ParsedHover {
    fn from((value, dark): (&serde_json::Value, bool)) -> Self {
        let Some(result) = value.get("result") else {
            return Self(Vec::new());
        };
        if result.is_null() {
            return Self(Vec::new());
        }
        let md = serde_json::from_value::<lsp_types::Hover>(result.clone())
            .map(|h| HoverContentsText::from(h.contents).0)
            .unwrap_or_default();
        Self(Vec::from(HoverMarkdown { text: &md, dark }))
    }
}

impl From<HoverMarkdown<'_>> for Vec<HoverBlock> {
    fn from(hover: HoverMarkdown<'_>) -> Self {
        let document = vmux_markdown::Document::from((vmux_markdown::Parser::PROSE, hover.text));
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
                        lines: HighlightedSnippet::from((code.code.as_str(), lang, hover.dark)).0,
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

fn offer(
    mut request: On<GuardedOffer>,
    views: Query<(&FileView, EditReadOnly)>,
    lookup: Lookup,
    mut commands: Commands,
) {
    let origin = request.origin;
    let Ok((view, editor)) = views.get(origin.owner) else {
        return;
    };
    if !OriginCurrent::from((
        &origin,
        view.path.as_path(),
        editor.core.revision.content,
        &lookup,
    ))
    .0
    {
        return;
    }
    let actions = mem::take(&mut request.event_mut().actions);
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
    views: Query<(&FileView, EditReadOnly, &OfferedCodeActions)>,
    lookup: Lookup,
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
    let Ok((view, editor, actions)) = views.get(entity) else {
        return;
    };
    if actions.1.owner != entity
        || !OriginCurrent::from((
            &actions.1,
            view.path.as_path(),
            editor.core.revision.content,
            &lookup,
        ))
        .0
    {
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
    let Some(key) = lookup.key_for(entity, path) else {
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
        && let Some(client) = lookup
            .server(key)
            .and_then(|server| lookup.transport(server))
    {
        let _response = vmux_lsp::WireReply::from((
            &client.handle,
            "workspace/executeCommand",
            serde_json::json!({
                "command": command.command,
                "arguments": command.arguments.unwrap_or_default(),
            }),
        ));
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

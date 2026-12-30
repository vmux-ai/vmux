use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::editor::KeymapKind;
use vmux_contract::event::FileViewMode;
use vmux_manifest::command::CommandInvocation;

#[cfg(test)]
use super::syntax::ParsedFixtureRequest;
use super::syntax::{CommandBatch, ExInputRequest, KeyInputRequest};
use crate::edit::command::{HandlesModeTransition, PreviewAllowed};
use crate::edit::core::{CaretCursorPos, PrimarySelection};
use crate::edit::document::Revision;
use crate::edit::ex::ExLineEdits;
use crate::edit::{EditCommand, EditCore};
use crate::host::editing::FileFindOpenRequest;
use crate::host::editing::document::*;
use crate::host::editing::effects::*;
use crate::host::editor::Editor;
use crate::host::keymap::EditorKeymap;
use crate::host::language::{
    EditorCompletionRequest, EditorDefinitionRequest, EditorHoverRequest, EditorReferencesRequest,
    EditorRenameRequest,
};
use crate::host::navigation::{CheckoutPreview, CheckoutTab, ReadOnlyPreview};
use crate::host::status::SharedFileViewMode;
use crate::keymap::vim::{MappedDispatch, RecordedDispatch, VimDispatched, VimInput, VimKeymap};
use crate::keymap::vscode::VscodeKey;
use vmux_contract::layout::tab::TabHierarchy;
use vmux_git::RepoInfoCache;

pub(super) struct DispatchPlugin;

impl Plugin for DispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(decode_key)
            .add_observer(decode_ex)
            .add_observer(route_text)
            .add_observer(route_selection)
            .add_observer(route_history)
            .add_observer(route_operator)
            .add_observer(route_effect);
        #[cfg(test)]
        app.add_observer(decode_fixture);
    }
}

#[derive(EntityEvent)]
struct DecodedCommand {
    #[event_target]
    entity: Entity,
    document: Option<uuid::Uuid>,
    command: EditCommand,
}

fn decode_key(
    trigger: On<KeyInputRequest>,
    mut documents: Query<(
        EditCore,
        Option<&Editor>,
        Option<&EditorKeymap>,
        &mut VimKeymap,
        Has<CheckoutPreview>,
    )>,
    modes: Query<&SharedFileViewMode>,
    info: Query<&RepoInfoCache>,
    hierarchy: TabHierarchy,
    tabs: Query<CheckoutTab>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let input = trigger.event();
    let Ok((core, cache, keymap, mut parser, has_preview)) = documents.get_mut(entity) else {
        return;
    };
    if core.revision.identity != input.document {
        return;
    }
    let kind = keymap.map_or(KeymapKind::Vim, |keymap| keymap.0);
    let read_only = ReadOnlyPreview::from((
        has_preview,
        entity,
        core.buffer.path.as_path(),
        info.single().ok(),
        &hierarchy,
        &tabs,
    ))
    .0;
    let mut candidate = if read_only && kind == KeymapKind::Vim {
        Some(parser.clone())
    } else {
        None
    };
    let mut decoded = Vec::new();
    let mode = match kind {
        KeymapKind::Vscode => {
            let _ = VscodeKey::from((&input.input, &mut decoded));
            core.mode.value
        }
        KeymapKind::Vim => {
            let parser_ref = candidate.as_mut().unwrap_or(&mut parser);
            let mut vim = VimInput {
                parser: parser_ref,
                mode: core.mode.value,
            };
            if vim.parser.replaying {
                let _ = VimDispatched::from((&mut vim, &input.input, &mut decoded));
            } else if !bool::from(&vim.parser.mappings)
                || !MappedDispatch::from((&mut vim, &input.input, &mut decoded)).0
            {
                let _ = RecordedDispatch::from((&mut vim, &input.input, &mut decoded));
            }
            vim.mode
        }
    };
    let _ = CommandBatch::from((&mut decoded, input.input.repeat));
    if modes
        .single()
        .is_ok_and(|mode| mode.0 == FileViewMode::Note)
        && let Some(blocks) =
            cache.and_then(|c| c.parsed_note.as_ref().map(|note| note.blocks.as_slice()))
    {
        let line = CaretCursorPos::from((&*core.buffer, PrimarySelection::from(&*core.carets).0))
            .0
            .line;
        let _ = CommandBatch::from((&mut decoded, blocks, line));
    }
    if read_only
        && decoded
            .iter()
            .any(|command| !PreviewAllowed::from(command).0)
    {
        VimInput {
            parser: &mut parser,
            mode: core.mode.value,
        }
        .reset();
        parser.pending_change.clear();
        parser.in_change = false;
        return;
    }
    if let Some(candidate) = candidate {
        *parser = candidate;
    }
    if mode != core.mode.value
        && !decoded
            .iter()
            .any(|command| HandlesModeTransition::from((command, mode)).0)
    {
        decoded.push(EditCommand::SetMode(mode));
    }
    let document = Some(core.revision.identity);
    for command in decoded {
        commands.trigger(DecodedCommand {
            entity,
            document,
            command,
        });
    }
}

fn decode_ex(trigger: On<ExInputRequest>, documents: Query<&Revision>, mut commands: Commands) {
    let entity = trigger.event_target();
    let input = trigger.event();
    let Ok(revision) = documents.get(entity) else {
        return;
    };
    if revision.identity != input.document {
        return;
    }
    let document = Some(revision.identity);
    for command in ExLineEdits::from(input.line.as_str()).0 {
        commands.trigger(DecodedCommand {
            entity,
            document,
            command,
        });
    }
}

#[cfg(test)]
fn decode_fixture(
    trigger: On<ParsedFixtureRequest>,
    documents: Query<&Revision>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let input = trigger.event();
    let Ok(revision) = documents.get(entity) else {
        return;
    };
    if revision.identity != input.document {
        return;
    }
    let document = Some(revision.identity);
    for command in input.commands.clone() {
        commands.trigger(DecodedCommand {
            entity,
            document,
            command,
        });
    }
}

fn route_text(trigger: On<DecodedCommand>, mut commands: Commands) {
    let entity = trigger.event_target();
    let document = trigger.document;
    match &trigger.command {
        EditCommand::InsertText(text) => commands.trigger(InsertTextRequest {
            entity,
            document,
            text: text.clone(),
        }),
        EditCommand::OvertypeText(text) => commands.trigger(OvertypeTextRequest {
            entity,
            document,
            text: text.clone(),
        }),
        EditCommand::ReplaceText(text) => commands.trigger(ReplaceTextRequest {
            entity,
            document,
            text: text.clone(),
        }),
        EditCommand::InsertNewline => commands.trigger(InsertNewlineRequest { entity, document }),
        EditCommand::InsertTab => commands.trigger(InsertTabRequest { entity, document }),
        EditCommand::DeleteBack => commands.trigger(DeleteBackRequest { entity, document }),
        EditCommand::DeleteForward => commands.trigger(DeleteForwardRequest { entity, document }),
        EditCommand::DeleteWordBack => commands.trigger(DeleteWordBackRequest { entity, document }),
        EditCommand::ReplaceChar { ch, count } => commands.trigger(ReplaceCharRequest {
            entity,
            document,
            ch: *ch,
            count: *count,
        }),
        _ => {}
    }
}

fn route_selection(trigger: On<DecodedCommand>, mut commands: Commands) {
    let entity = trigger.event_target();
    let document = trigger.document;
    match &trigger.command {
        EditCommand::Move(motion) => commands.trigger(MoveRequest {
            entity,
            document,
            motion: *motion,
        }),
        EditCommand::Select(motion) => commands.trigger(SelectRequest {
            entity,
            document,
            motion: *motion,
        }),
        EditCommand::SetMode(mode) => commands.trigger(ModeRequest {
            entity,
            document,
            mode: *mode,
        }),
        EditCommand::BeginBlockInsert { after } => commands.trigger(BeginBlockInsertRequest {
            entity,
            document,
            after: *after,
        }),
        EditCommand::FinishBlockInsert { text } => commands.trigger(FinishBlockInsertRequest {
            entity,
            document,
            text: text.clone(),
        }),
        EditCommand::SwapSelectionEnds => {
            commands.trigger(SwapSelectionRequest { entity, document })
        }
        EditCommand::SelectTextObject(object) => commands.trigger(SelectObjectRequest {
            entity,
            document,
            object: *object,
        }),
        EditCommand::SelectAllOccurrences => {
            commands.trigger(SelectOccurrencesRequest { entity, document })
        }
        EditCommand::CollapseCarets => commands.trigger(CollapseCaretsRequest { entity, document }),
        EditCommand::AddCaretVertically(direction) => commands.trigger(AddCaretRequest {
            entity,
            document,
            direction: *direction,
        }),
        _ => {}
    }
}

fn route_history(trigger: On<DecodedCommand>, mut commands: Commands) {
    let entity = trigger.event_target();
    let document = trigger.document;
    match &trigger.command {
        EditCommand::Undo => commands.trigger(UndoRequest { entity, document }),
        EditCommand::Redo => commands.trigger(RedoRequest { entity, document }),
        EditCommand::UndoTime { forward, count } => commands.trigger(UndoTimeRequest {
            entity,
            document,
            forward: *forward,
            count: *count,
        }),
        EditCommand::SetSearch { pattern, forward } => commands.trigger(SearchRequest {
            entity,
            document,
            pattern: pattern.clone(),
            forward: *forward,
        }),
        EditCommand::SearchWord { forward } => commands.trigger(SearchWordRequest {
            entity,
            document,
            forward: *forward,
        }),
        EditCommand::ClearSearchHighlight => {
            commands.trigger(ClearSearchHighlightRequest { entity, document })
        }
        EditCommand::SetMark(name) => commands.trigger(MarkRequest {
            entity,
            document,
            name: *name,
        }),
        EditCommand::GotoMark { name, linewise } => commands.trigger(GotoMarkRequest {
            entity,
            document,
            name: *name,
            linewise: *linewise,
        }),
        EditCommand::JumpList { back, count } => commands.trigger(JumpRequest {
            entity,
            document,
            back: *back,
            count: *count,
        }),
        EditCommand::ChangeList { back, count } => commands.trigger(ChangeRequest {
            entity,
            document,
            back: *back,
            count: *count,
        }),
        _ => {}
    }
}

fn route_operator(trigger: On<DecodedCommand>, mut commands: Commands) {
    let entity = trigger.event_target();
    let document = trigger.document;
    match &trigger.command {
        EditCommand::Op {
            operator,
            target,
            register,
        } => commands.trigger(OperatorRequest {
            entity,
            document,
            operator: *operator,
            target: *target,
            register: *register,
        }),
        EditCommand::Put {
            before,
            count,
            register,
        } => commands.trigger(PutRequest {
            entity,
            document,
            before: *before,
            count: *count,
            register: *register,
        }),
        EditCommand::JoinLines { count, spaces } => commands.trigger(JoinLinesRequest {
            entity,
            document,
            count: *count,
            spaces: *spaces,
        }),
        EditCommand::OpenLine { above } => commands.trigger(OpenLineRequest {
            entity,
            document,
            above: *above,
        }),
        EditCommand::Substitute {
            range,
            pattern,
            replacement,
            all,
        } => commands.trigger(SubstituteRequest {
            entity,
            document,
            range: *range,
            pattern: pattern.clone(),
            replacement: replacement.clone(),
            all: *all,
        }),
        EditCommand::ExDelete(range) => commands.trigger(DeleteLinesRequest {
            entity,
            document,
            range: *range,
        }),
        EditCommand::ExYank(range) => commands.trigger(YankLinesRequest {
            entity,
            document,
            range: *range,
        }),
        EditCommand::Reshape(shape) => commands.trigger(ReshapeRequest {
            entity,
            document,
            shape: *shape,
        }),
        EditCommand::Increment(delta) => commands.trigger(IncrementRequest {
            entity,
            document,
            delta: *delta,
        }),
        _ => {}
    }
}

fn route_effect(trigger: On<DecodedCommand>, mut commands: Commands) {
    let entity = trigger.event_target();
    let document = trigger.document;
    match &trigger.command {
        EditCommand::Save => commands.trigger(SaveRequest {
            entity,
            document,
            encoding: None,
        }),
        EditCommand::Paste => commands.trigger(PasteRequest { entity, document }),
        EditCommand::ScrollViewport(lines) => commands.trigger(ScrollRequest {
            entity,
            document,
            lines: *lines,
        }),
        EditCommand::ScrollCursorTo(placement) => commands.trigger(ScrollCursorRequest {
            entity,
            document,
            placement: *placement,
        }),
        EditCommand::FoldToggle => commands.trigger(FoldToggleRequest { entity, document }),
        EditCommand::FoldOpen => commands.trigger(FoldOpenRequest { entity, document }),
        EditCommand::FoldClose => commands.trigger(FoldCloseRequest { entity, document }),
        EditCommand::FoldToggleRecursive => {
            commands.trigger(FoldToggleRecursiveRequest { entity, document })
        }
        EditCommand::FoldAll => commands.trigger(FoldAllRequest { entity, document }),
        EditCommand::UnfoldAll => commands.trigger(UnfoldAllRequest { entity, document }),
        EditCommand::Hover => commands.trigger(EditorHoverRequest::from(entity)),
        EditCommand::GotoDefinition => commands.trigger(EditorDefinitionRequest::from(entity)),
        EditCommand::FindReferences => commands.trigger(EditorReferencesRequest::from(entity)),
        EditCommand::BeginRename => commands.trigger(EditorRenameRequest::from(entity)),
        EditCommand::TriggerCompletion => commands.trigger(EditorCompletionRequest::from(entity)),
        EditCommand::OpenFind { forward } => commands.trigger(FileFindOpenRequest {
            entity,
            forward: *forward,
        }),
        EditCommand::OpenCommandLine => {
            commands.write_message(CommandInvocation::new(entity, "browser_open_ex_bar"));
        }
        _ => {}
    }
}

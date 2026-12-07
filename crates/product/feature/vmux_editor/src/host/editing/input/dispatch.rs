use bevy::prelude::*;
use vmux_api::editor::KeymapKind;
use vmux_command::CommandInvocation;
use vmux_ecs::event::FileViewMode;

#[cfg(test)]
use super::syntax::ParsedFixtureRequest;
use super::syntax::{ExInputRequest, KeyInputRequest, SyntaxInput};
use crate::edit::{EditCommand, EditCore};
use crate::host::editing::document::*;
use crate::host::editing::effects::*;
use crate::host::editing::{FileFindOpenRequest, PreviewAccess};
use crate::host::editor::Editor;
use crate::host::keymap::EditorKeymap;
use crate::host::language::{
    EditorCompletionRequest, EditorDefinitionRequest, EditorHoverRequest, EditorReferencesRequest,
    EditorRenameRequest,
};
use crate::host::status::SharedFileViewMode;

pub(super) struct DispatchPlugin;

impl Plugin for DispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(decode::<KeyInputRequest>)
            .add_observer(decode::<ExInputRequest>);
        #[cfg(test)]
        app.add_observer(decode_fixture);
    }
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn decode_fixture(
    trigger: On<ParsedFixtureRequest>,
    documents: Query<(
        EditCore,
        Option<&Editor>,
        Option<&EditorKeymap>,
        &mut crate::keymap::vim::VimKeymap,
    )>,
    modes: Query<&SharedFileViewMode>,
    preview: PreviewAccess,
    text: TextCommandDispatch,
    selection: SelectionCommandDispatch,
    history: HistoryCommandDispatch,
    operator: OperatorCommandDispatch,
    effect: EffectCommandDispatch,
) {
    decode(
        trigger, documents, modes, preview, text, selection, history, operator, effect,
    );
}

#[derive(bevy::ecs::system::SystemParam)]
struct TextCommandDispatch<'w, 's> {
    commands: Commands<'w, 's>,
}

#[derive(bevy::ecs::system::SystemParam)]
struct SelectionCommandDispatch<'w, 's> {
    commands: Commands<'w, 's>,
}

#[derive(bevy::ecs::system::SystemParam)]
struct HistoryCommandDispatch<'w, 's> {
    commands: Commands<'w, 's>,
}

#[derive(bevy::ecs::system::SystemParam)]
struct OperatorCommandDispatch<'w, 's> {
    commands: Commands<'w, 's>,
}

#[derive(bevy::ecs::system::SystemParam)]
struct EffectCommandDispatch<'w, 's> {
    commands: Commands<'w, 's>,
}

#[allow(clippy::too_many_arguments)]
fn decode<T: SyntaxInput>(
    trigger: On<T>,
    mut documents: Query<(
        EditCore,
        Option<&Editor>,
        Option<&EditorKeymap>,
        &mut crate::keymap::vim::VimKeymap,
    )>,
    modes: Query<&SharedFileViewMode>,
    preview: PreviewAccess,
    mut text: TextCommandDispatch,
    mut selection: SelectionCommandDispatch,
    mut history: HistoryCommandDispatch,
    mut operator: OperatorCommandDispatch,
    mut effect: EffectCommandDispatch,
) {
    let entity = trigger.event_target();
    let input = trigger.event();
    let Ok((core, cache, keymap, mut parser)) = documents.get_mut(entity) else {
        return;
    };
    if core.revision.identity != input.document() {
        return;
    }
    let kind = keymap.map_or(KeymapKind::Vim, |keymap| keymap.0);
    let read_only = preview.read_only(entity, &core.buffer.path);
    let mut candidate = if T::KEY && read_only && kind == KeymapKind::Vim {
        Some(parser.clone())
    } else {
        None
    };
    let (decoded, mode) = match candidate.as_mut() {
        Some(candidate) => input.parsed(core.mode.value, kind, candidate),
        None => input.parsed(core.mode.value, kind, &mut parser),
    };
    let mut decoded = input.accelerated(decoded);
    if T::KEY
        && modes
            .single()
            .is_ok_and(|mode| mode.0 == FileViewMode::Note)
        && let Some(blocks) = cache.and_then(Editor::note_blocks)
    {
        decoded = input.remapped(decoded, blocks, core.cursor_pos().line);
    }
    if T::KEY && read_only && decoded.iter().any(|command| !command.allowed_in_preview()) {
        parser.reject(core.mode.value);
        return;
    }
    if let Some(candidate) = candidate {
        *parser = candidate;
    }
    if mode != core.mode.value
        && !decoded
            .iter()
            .any(|command| matches!(command, EditCommand::SetMode(value) if *value == mode))
    {
        decoded.push(EditCommand::SetMode(mode));
    }
    let document = Some(core.revision.identity);
    for command in decoded {
        let Some(command) = text.encode(command, entity, document) else {
            continue;
        };
        let Some(command) = selection.encode(command, entity, document) else {
            continue;
        };
        let Some(command) = history.encode(command, entity, document) else {
            continue;
        };
        let Some(command) = operator.encode(command, entity, document) else {
            continue;
        };
        effect.emit(command, entity, document);
    }
}

impl TextCommandDispatch<'_, '_> {
    fn encode(
        &mut self,
        command: EditCommand,
        entity: Entity,
        document: Option<uuid::Uuid>,
    ) -> Option<EditCommand> {
        match command {
            EditCommand::InsertText(t) => {
                self.commands.trigger(InsertTextRequest {
                    entity,
                    document,
                    text: t,
                });
            }
            EditCommand::OvertypeText(t) => {
                self.commands.trigger(OvertypeTextRequest {
                    entity,
                    document,
                    text: t,
                });
            }
            EditCommand::ReplaceText(t) => {
                self.commands.trigger(ReplaceTextRequest {
                    entity,
                    document,
                    text: t,
                });
            }
            EditCommand::InsertNewline => {
                self.commands
                    .trigger(InsertNewlineRequest { entity, document });
            }
            EditCommand::InsertTab => {
                self.commands.trigger(InsertTabRequest { entity, document });
            }
            EditCommand::DeleteBack => {
                self.commands
                    .trigger(DeleteBackRequest { entity, document });
            }
            EditCommand::DeleteForward => {
                self.commands
                    .trigger(DeleteForwardRequest { entity, document });
            }
            EditCommand::DeleteWordBack => {
                self.commands
                    .trigger(DeleteWordBackRequest { entity, document });
            }
            EditCommand::ReplaceChar { ch, count } => {
                self.commands.trigger(ReplaceCharRequest {
                    entity,
                    document,
                    ch,
                    count,
                });
            }
            effect => return Some(effect),
        }
        None
    }
}

impl SelectionCommandDispatch<'_, '_> {
    fn encode(
        &mut self,
        command: EditCommand,
        entity: Entity,
        document: Option<uuid::Uuid>,
    ) -> Option<EditCommand> {
        match command {
            EditCommand::Move(m) => {
                self.commands.trigger(MoveRequest {
                    entity,
                    document,
                    motion: m,
                });
            }
            EditCommand::Select(m) => {
                self.commands.trigger(SelectRequest {
                    entity,
                    document,
                    motion: m,
                });
            }
            EditCommand::SetMode(m) => {
                self.commands.trigger(ModeRequest {
                    entity,
                    document,
                    mode: m,
                });
            }
            EditCommand::BeginBlockInsert { after } => {
                self.commands.trigger(BeginBlockInsertRequest {
                    entity,
                    document,
                    after,
                });
            }
            EditCommand::FinishBlockInsert { text } => {
                self.commands.trigger(FinishBlockInsertRequest {
                    entity,
                    document,
                    text,
                });
            }
            EditCommand::SwapSelectionEnds => {
                self.commands
                    .trigger(SwapSelectionRequest { entity, document });
            }
            EditCommand::SelectTextObject(obj) => {
                self.commands.trigger(SelectObjectRequest {
                    entity,
                    document,
                    object: obj,
                });
            }
            EditCommand::SelectAllOccurrences => {
                self.commands
                    .trigger(SelectOccurrencesRequest { entity, document });
            }
            EditCommand::CollapseCarets => {
                self.commands
                    .trigger(CollapseCaretsRequest { entity, document });
            }
            EditCommand::AddCaretVertically(direction) => {
                self.commands.trigger(AddCaretRequest {
                    entity,
                    document,
                    direction,
                });
            }
            effect => return Some(effect),
        }
        None
    }
}

impl HistoryCommandDispatch<'_, '_> {
    fn encode(
        &mut self,
        command: EditCommand,
        entity: Entity,
        document: Option<uuid::Uuid>,
    ) -> Option<EditCommand> {
        match command {
            EditCommand::Undo => {
                self.commands.trigger(UndoRequest { entity, document });
            }
            EditCommand::Redo => {
                self.commands.trigger(RedoRequest { entity, document });
            }
            EditCommand::UndoTime { forward, count } => {
                self.commands.trigger(UndoTimeRequest {
                    entity,
                    document,
                    forward,
                    count,
                });
            }
            EditCommand::SetSearch { pattern, forward } => {
                self.commands.trigger(SearchRequest {
                    entity,
                    document,
                    pattern,
                    forward,
                });
            }
            EditCommand::SearchWord { forward } => {
                self.commands.trigger(SearchWordRequest {
                    entity,
                    document,
                    forward,
                });
            }
            EditCommand::ClearSearchHighlight => {
                self.commands
                    .trigger(ClearSearchHighlightRequest { entity, document });
            }
            EditCommand::SetMark(name) => {
                self.commands.trigger(MarkRequest {
                    entity,
                    document,
                    name,
                });
            }
            EditCommand::GotoMark { name, linewise } => {
                self.commands.trigger(GotoMarkRequest {
                    entity,
                    document,
                    name,
                    linewise,
                });
            }
            EditCommand::JumpList { back, count } => {
                self.commands.trigger(JumpRequest {
                    entity,
                    document,
                    back,
                    count,
                });
            }
            EditCommand::ChangeList { back, count } => {
                self.commands.trigger(ChangeRequest {
                    entity,
                    document,
                    back,
                    count,
                });
            }
            effect => return Some(effect),
        }
        None
    }
}

impl OperatorCommandDispatch<'_, '_> {
    fn encode(
        &mut self,
        command: EditCommand,
        entity: Entity,
        document: Option<uuid::Uuid>,
    ) -> Option<EditCommand> {
        match command {
            EditCommand::Op {
                operator,
                target,
                register,
            } => {
                self.commands.trigger(OperatorRequest {
                    entity,
                    document,
                    operator,
                    target,
                    register,
                });
            }
            EditCommand::Put {
                before,
                count,
                register,
            } => {
                self.commands.trigger(PutRequest {
                    entity,
                    document,
                    before,
                    count,
                    register,
                });
            }
            EditCommand::JoinLines { count, spaces } => {
                self.commands.trigger(JoinLinesRequest {
                    entity,
                    document,
                    count,
                    spaces,
                });
            }
            EditCommand::OpenLine { above } => {
                self.commands.trigger(OpenLineRequest {
                    entity,
                    document,
                    above,
                });
            }
            EditCommand::Substitute {
                range,
                pattern,
                replacement,
                all,
            } => {
                self.commands.trigger(SubstituteRequest {
                    entity,
                    document,
                    range,
                    pattern,
                    replacement,
                    all,
                });
            }
            EditCommand::ExDelete(range) => {
                self.commands.trigger(DeleteLinesRequest {
                    entity,
                    document,
                    range,
                });
            }
            EditCommand::ExYank(range) => {
                self.commands.trigger(YankLinesRequest {
                    entity,
                    document,
                    range,
                });
            }
            EditCommand::Reshape(shape) => {
                self.commands.trigger(ReshapeRequest {
                    entity,
                    document,
                    shape,
                });
            }
            EditCommand::Increment(delta) => {
                self.commands.trigger(IncrementRequest {
                    entity,
                    document,
                    delta,
                });
            }
            effect => return Some(effect),
        }
        None
    }
}

impl EffectCommandDispatch<'_, '_> {
    fn emit(&mut self, command: EditCommand, entity: Entity, document: Option<uuid::Uuid>) {
        match command {
            EditCommand::Save => {
                self.commands.trigger(SaveRequest {
                    entity,
                    document,
                    encoding: None,
                });
            }
            EditCommand::Paste => {
                self.commands.trigger(PasteRequest { entity, document });
            }
            EditCommand::ScrollViewport(lines) => {
                self.commands.trigger(ScrollRequest {
                    entity,
                    document,
                    lines,
                });
            }
            EditCommand::ScrollCursorTo(placement) => {
                self.commands.trigger(ScrollCursorRequest {
                    entity,
                    document,
                    placement,
                });
            }
            EditCommand::FoldToggle => {
                self.commands
                    .trigger(FoldToggleRequest { entity, document });
            }
            EditCommand::FoldOpen => {
                self.commands.trigger(FoldOpenRequest { entity, document });
            }
            EditCommand::FoldClose => {
                self.commands.trigger(FoldCloseRequest { entity, document });
            }
            EditCommand::FoldToggleRecursive => {
                self.commands
                    .trigger(FoldToggleRecursiveRequest { entity, document });
            }
            EditCommand::FoldAll => {
                self.commands.trigger(FoldAllRequest { entity, document });
            }
            EditCommand::UnfoldAll => {
                self.commands.trigger(UnfoldAllRequest { entity, document });
            }
            EditCommand::Hover => {
                self.commands.trigger(EditorHoverRequest::from(entity));
            }
            EditCommand::GotoDefinition => {
                self.commands.trigger(EditorDefinitionRequest::from(entity));
            }
            EditCommand::FindReferences => {
                self.commands.trigger(EditorReferencesRequest::from(entity));
            }
            EditCommand::BeginRename => {
                self.commands.trigger(EditorRenameRequest::from(entity));
            }
            EditCommand::TriggerCompletion => {
                self.commands.trigger(EditorCompletionRequest::from(entity));
            }
            EditCommand::OpenFind { forward } => {
                self.commands
                    .trigger(FileFindOpenRequest::new(entity, forward));
            }
            EditCommand::OpenCommandLine => {
                self.commands
                    .write_message(CommandInvocation::new(entity, "browser_open_ex_bar"));
            }
            _ => {}
        }
    }
}

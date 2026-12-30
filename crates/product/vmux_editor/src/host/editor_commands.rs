use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_manifest::command::{CommandBindingPlugin, CommandDispatch};

use crate::edit::command::{Motion, Operator, Target, VerticalDirection};
use crate::edit::document::Revision;
use crate::host::editing::document::{
    AddCaretRequest, MoveRequest, OperatorRequest, RedoRequest, SelectOccurrencesRequest,
    SelectRequest, UndoRequest,
};
use crate::host::editing::effects::{
    FoldAllRequest, FoldCloseRequest, FoldOpenRequest, PasteRequest, SaveRequest, UnfoldAllRequest,
};
use crate::host::language::{
    EditorCodeActionRequest, EditorCompletionRequest, EditorDefinitionRequest,
    EditorFormatDocumentRequest, EditorImplementationRequest, EditorReferencesRequest,
    EditorRenameRequest,
};

pub(super) struct EditorCommandsPlugin;

impl Plugin for EditorCommandsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(CommandBindingPlugin {
            registrations: &[
                EditorSaveBinding::COMMAND_BINDING,
                EditorUndoBinding::COMMAND_BINDING,
                EditorRedoBinding::COMMAND_BINDING,
                EditorCutBinding::COMMAND_BINDING,
                EditorCopyBinding::COMMAND_BINDING,
                EditorPasteBinding::COMMAND_BINDING,
                EditorSelectAllBinding::COMMAND_BINDING,
                EditorAddCaretAboveBinding::COMMAND_BINDING,
                EditorAddCaretBelowBinding::COMMAND_BINDING,
                EditorFoldBinding::COMMAND_BINDING,
                EditorUnfoldBinding::COMMAND_BINDING,
                EditorFoldAllBinding::COMMAND_BINDING,
                EditorUnfoldAllBinding::COMMAND_BINDING,
                EditorTriggerCompletionBinding::COMMAND_BINDING,
                EditorGotoDefinitionBinding::COMMAND_BINDING,
                EditorFindReferencesBinding::COMMAND_BINDING,
                EditorGotoImplementationBinding::COMMAND_BINDING,
                EditorRenameSymbolBinding::COMMAND_BINDING,
                EditorChangeAllOccurrencesBinding::COMMAND_BINDING,
                EditorFormatDocumentBinding::COMMAND_BINDING,
                EditorCodeActionBinding::COMMAND_BINDING,
            ],
        })
        .add_observer(save)
        .add_observer(undo)
        .add_observer(redo)
        .add_observer(cut)
        .add_observer(copy)
        .add_observer(paste)
        .add_observer(select_all)
        .add_observer(add_caret_above)
        .add_observer(add_caret_below)
        .add_observer(fold)
        .add_observer(unfold)
        .add_observer(fold_all)
        .add_observer(unfold_all)
        .add_observer(trigger_completion)
        .add_observer(goto_definition)
        .add_observer(find_references)
        .add_observer(goto_implementation)
        .add_observer(rename_symbol)
        .add_observer(change_all_occurrences)
        .add_observer(format_document)
        .add_observer(code_action);
    }
}

#[vmux_manifest::command::command]
struct EditorSaveBinding;

#[vmux_manifest::command::command]
struct EditorUndoBinding;

#[vmux_manifest::command::command]
struct EditorRedoBinding;

#[vmux_manifest::command::command]
struct EditorCutBinding;

#[vmux_manifest::command::command]
struct EditorCopyBinding;

#[vmux_manifest::command::command]
struct EditorPasteBinding;

#[vmux_manifest::command::command]
struct EditorSelectAllBinding;

#[vmux_manifest::command::command]
struct EditorAddCaretAboveBinding;

#[vmux_manifest::command::command]
struct EditorAddCaretBelowBinding;

#[vmux_manifest::command::command]
struct EditorFoldBinding;

#[vmux_manifest::command::command]
struct EditorUnfoldBinding;

#[vmux_manifest::command::command]
struct EditorFoldAllBinding;

#[vmux_manifest::command::command]
struct EditorUnfoldAllBinding;

#[vmux_manifest::command::command]
struct EditorTriggerCompletionBinding;

#[vmux_manifest::command::command]
struct EditorGotoDefinitionBinding;

#[vmux_manifest::command::command]
struct EditorFindReferencesBinding;

#[vmux_manifest::command::command]
struct EditorGotoImplementationBinding;

#[vmux_manifest::command::command]
struct EditorRenameSymbolBinding;

#[vmux_manifest::command::command]
struct EditorChangeAllOccurrencesBinding;

#[vmux_manifest::command::command]
struct EditorFormatDocumentBinding;

#[vmux_manifest::command::command]
struct EditorCodeActionBinding;

fn save(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<EditorSaveBinding>>,
    documents: Query<&Revision>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let entity = trigger.event().invocation.caller;
    let Ok(revision) = documents.get(entity) else {
        return;
    };
    commands.trigger(SaveRequest {
        entity,
        document: Some(revision.identity),
        encoding: None,
    });
}

fn undo(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<EditorUndoBinding>>,
    documents: Query<&Revision>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let entity = trigger.event().invocation.caller;
    let Ok(revision) = documents.get(entity) else {
        return;
    };
    commands.trigger(UndoRequest {
        entity,
        document: Some(revision.identity),
    });
}

fn redo(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<EditorRedoBinding>>,
    documents: Query<&Revision>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let entity = trigger.event().invocation.caller;
    let Ok(revision) = documents.get(entity) else {
        return;
    };
    commands.trigger(RedoRequest {
        entity,
        document: Some(revision.identity),
    });
}

fn cut(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<EditorCutBinding>>,
    documents: Query<&Revision>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let entity = trigger.event().invocation.caller;
    let Ok(revision) = documents.get(entity) else {
        return;
    };
    commands.trigger(OperatorRequest {
        entity,
        document: Some(revision.identity),
        operator: Operator::Delete,
        target: Target::Selection,
        register: None,
    });
}

fn copy(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<EditorCopyBinding>>,
    documents: Query<&Revision>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let entity = trigger.event().invocation.caller;
    let Ok(revision) = documents.get(entity) else {
        return;
    };
    commands.trigger(OperatorRequest {
        entity,
        document: Some(revision.identity),
        operator: Operator::Yank,
        target: Target::Selection,
        register: None,
    });
}

fn paste(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<EditorPasteBinding>>,
    documents: Query<&Revision>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let entity = trigger.event().invocation.caller;
    let Ok(revision) = documents.get(entity) else {
        return;
    };
    commands.trigger(PasteRequest {
        entity,
        document: Some(revision.identity),
    });
}

fn select_all(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<EditorSelectAllBinding>>,
    documents: Query<&Revision>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let entity = trigger.event().invocation.caller;
    let Ok(revision) = documents.get(entity) else {
        return;
    };
    let document = Some(revision.identity);
    commands.trigger(MoveRequest {
        entity,
        document,
        motion: Motion::DocStart,
    });
    commands.trigger(SelectRequest {
        entity,
        document,
        motion: Motion::DocEnd,
    });
}

fn add_caret_above(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<EditorAddCaretAboveBinding>>,
    documents: Query<&Revision>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let entity = trigger.event().invocation.caller;
    let Ok(revision) = documents.get(entity) else {
        return;
    };
    commands.trigger(AddCaretRequest {
        entity,
        document: Some(revision.identity),
        direction: VerticalDirection::Up,
    });
}

fn add_caret_below(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<EditorAddCaretBelowBinding>>,
    documents: Query<&Revision>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let entity = trigger.event().invocation.caller;
    let Ok(revision) = documents.get(entity) else {
        return;
    };
    commands.trigger(AddCaretRequest {
        entity,
        document: Some(revision.identity),
        direction: VerticalDirection::Down,
    });
}

fn fold(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<EditorFoldBinding>>,
    documents: Query<&Revision>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let entity = trigger.event().invocation.caller;
    let Ok(revision) = documents.get(entity) else {
        return;
    };
    commands.trigger(FoldCloseRequest {
        entity,
        document: Some(revision.identity),
    });
}

fn unfold(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<EditorUnfoldBinding>>,
    documents: Query<&Revision>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let entity = trigger.event().invocation.caller;
    let Ok(revision) = documents.get(entity) else {
        return;
    };
    commands.trigger(FoldOpenRequest {
        entity,
        document: Some(revision.identity),
    });
}

fn fold_all(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<EditorFoldAllBinding>>,
    documents: Query<&Revision>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let entity = trigger.event().invocation.caller;
    let Ok(revision) = documents.get(entity) else {
        return;
    };
    commands.trigger(FoldAllRequest {
        entity,
        document: Some(revision.identity),
    });
}

fn unfold_all(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<EditorUnfoldAllBinding>>,
    documents: Query<&Revision>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let entity = trigger.event().invocation.caller;
    let Ok(revision) = documents.get(entity) else {
        return;
    };
    commands.trigger(UnfoldAllRequest {
        entity,
        document: Some(revision.identity),
    });
}

fn trigger_completion(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<EditorTriggerCompletionBinding>>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    commands.trigger(EditorCompletionRequest::from(
        trigger.event().invocation.caller,
    ));
}

fn goto_definition(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<EditorGotoDefinitionBinding>>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    commands.trigger(EditorDefinitionRequest::from(
        trigger.event().invocation.caller,
    ));
}

fn find_references(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<EditorFindReferencesBinding>>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    commands.trigger(EditorReferencesRequest::from(
        trigger.event().invocation.caller,
    ));
}

fn goto_implementation(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<EditorGotoImplementationBinding>>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    commands.trigger(EditorImplementationRequest::from(
        trigger.event().invocation.caller,
    ));
}

fn rename_symbol(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<EditorRenameSymbolBinding>>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    commands.trigger(EditorRenameRequest::from(trigger.event().invocation.caller));
}

fn change_all_occurrences(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<EditorChangeAllOccurrencesBinding>>,
    documents: Query<&Revision>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let entity = trigger.event().invocation.caller;
    let Ok(revision) = documents.get(entity) else {
        return;
    };
    commands.trigger(SelectOccurrencesRequest {
        entity,
        document: Some(revision.identity),
    });
}

fn format_document(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<EditorFormatDocumentBinding>>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    commands.trigger(EditorFormatDocumentRequest::from(
        trigger.event().invocation.caller,
    ));
}

fn code_action(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<EditorCodeActionBinding>>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    commands.trigger(EditorCodeActionRequest::from(
        trigger.event().invocation.caller,
    ));
}

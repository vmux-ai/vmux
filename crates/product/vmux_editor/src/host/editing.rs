use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::command_bar::ExRequest;
use vmux_api::editor::KeymapKind;
use vmux_api::input::KeyStroke;
#[cfg(test)]
use vmux_cef::prelude::Browsers;
use vmux_contract::event::*;
use vmux_contract::layout::stack::FocusedStack;
use vmux_ecs::scroll::ScrollWindow;
use vmux_ecs::{DomainSet, PipelinePlugin, UiEvent, UiIpcEventPlugin};
use vmux_manifest::command::{
    CommandBarDismiss, CommandBarOpenRequest, CommandMessagePlugin, KeyCombo, KeyContext, Keymap,
    KeymapView, ScopedCommand,
};

use crate::EditorSettings;
#[cfg(test)]
use crate::edit::EditCommand;
use crate::edit::document::Revision;
use crate::edit::{EditMode, Motion, Selection};
use crate::event::{
    DocumentFindInput, DocumentKeyInput, DocumentPointerInput, DocumentPropertyInput,
    DocumentTextInput,
};
use crate::host::edit::buffer::{BufferCoords, BufferOffset};
use crate::host::edit::core::{CaretSet, CellChar, PrimarySelection};
use crate::host::editor::{Edit, EditReadOnly, Editor, FileDocumentRevision};
use crate::host::keymap::{EditorKeymap, KeymapConfig};
use crate::host::language::WikiCompletionRequest;
use crate::host::markdown::FrontmatterPropertyPatch;
use crate::host::note::NoteSent;
use crate::host::viewport::{CursorRenderRequest, FileViewport, ViewportRenderRequest};
use crate::keymap::vim::VimKeymap;
use crate::keymap::{KeyInput, Mods};

pub(super) use execution::{ClipboardHandle, EditExecutionPlugin};

pub(crate) mod document;
pub(crate) mod effects;
mod execution;
pub(crate) mod input;
#[cfg(test)]
mod tests;

pub(crate) struct CaretToggled;

pub(super) struct EditorPlugin;

impl Plugin for EditorPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            PipelinePlugin,
            EditExecutionPlugin,
            CommandMessagePlugin {
                registrations: &[OpenExRequest::COMMAND_MESSAGE],
            },
        ))
        .add_message::<CommandBarOpenRequest>()
        .add_plugins(UiIpcEventPlugin::<(
            FileOpenEvent,
            DocumentTextInput,
            DocumentKeyInput,
            DocumentPointerInput,
            FileCheckoutPreviewRequest,
        )>::default())
        .add_plugins(UiIpcEventPlugin::<(
            KnowledgeLinkOpen,
            DocumentPropertyInput,
            DocumentFindInput,
        )>::default())
        .add_plugins(UiIpcEventPlugin::<(ExRequest,)>::default())
        .add_message::<ExLineSubmitted>()
        .add_message::<OpenExRequest>()
        .add_systems(Update, open_ex.in_set(DomainSet::Domain))
        .add_observer(file_key)
        .add_observer(document_key)
        .add_observer(file_text_input)
        .add_observer(file_pointer)
        .add_systems(
            Update,
            (
                reapply_keymap_on_change,
                run_submitted_ex_lines.in_set(super::file_lifecycle::FileWriteSet),
            ),
        )
        .add_observer(open_file_find)
        .add_observer(close_file_find)
        .add_observer(file_find_request)
        .add_observer(file_property_edit)
        .add_observer(submit_ex);
    }
}

#[vmux_manifest::command::command("browser_open_ex_bar")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
struct OpenExRequest;

#[derive(Message, Clone)]
pub(super) struct ExLineSubmitted {
    pub(super) stack: Option<Entity>,
    pub(super) line: String,
}

fn open_ex(
    mut requests: PopulatedMessageReader<OpenExRequest>,
    mut open: MessageWriter<CommandBarOpenRequest>,
) {
    if requests.read().count() > 0 {
        open.write(CommandBarOpenRequest::from(":"));
    }
}

fn submit_ex(
    trigger: On<UiEvent<ExRequest>>,
    focus: FocusedStack,
    mut submitted: MessageWriter<ExLineSubmitted>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    submitted.write(ExLineSubmitted {
        stack: focus.stack,
        line: trigger.event().payload.line.clone(),
    });
    commands.trigger(CommandBarDismiss {
        webview,
        restore_keyboard: true,
    });
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub(crate) struct FileFindState {
    open: bool,
    forward: bool,
    query: String,
    regex: bool,
    revision: u64,
}

impl Default for FileFindState {
    fn default() -> Self {
        Self {
            open: false,
            forward: true,
            query: String::new(),
            regex: false,
            revision: 0,
        }
    }
}

#[derive(EntityEvent)]
pub(crate) struct FileFindOpenRequest {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) forward: bool,
}

#[derive(EntityEvent)]
struct FileFindCloseRequest {
    #[event_target]
    entity: Entity,
}

impl From<Entity> for FileFindCloseRequest {
    fn from(entity: Entity) -> Self {
        Self { entity }
    }
}

fn open_file_find(
    trigger: On<FileFindOpenRequest>,
    settings: Query<&EditorSettings>,
    mut states: Query<&mut FileFindState>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(mut state) = states.get_mut(entity) else {
        return;
    };
    state.open = true;
    state.forward = trigger.event().forward;
    state.query.clear();
    state.regex = settings
        .iter()
        .next()
        .is_some_and(|settings| settings.keymap == KeymapKind::Vim);
    state.revision = state.revision.wrapping_add(1).max(1);
    commands.trigger(vmux_contract::FileUiStateWrite::from_event(
        entity,
        &FileFindEvent {
            open: state.open,
            forward: state.forward,
            query: state.query.clone(),
            regex: state.regex,
            revision: state.revision,
        },
    ));
}

fn close_file_find(
    trigger: On<FileFindCloseRequest>,
    mut states: Query<&mut FileFindState>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(mut state) = states.get_mut(entity) else {
        return;
    };
    state.open = false;
    state.query.clear();
    state.revision = state.revision.wrapping_add(1).max(1);
    commands.trigger(vmux_contract::FileUiStateWrite::from_event(
        entity,
        &FileFindEvent {
            open: state.open,
            forward: state.forward,
            query: state.query.clone(),
            regex: state.regex,
            revision: state.revision,
        },
    ));
}

#[cfg(test)]
pub(super) struct EditRequest {
    entity: Entity,
    commands: Vec<EditCommand>,
}

#[cfg(test)]
impl EditRequest {
    #[cfg(test)]
    pub(super) fn emit(self, document: uuid::Uuid, commands: &mut Commands) {
        commands.trigger(input::ParsedFixtureRequest {
            entity: self.entity,
            document,
            commands: self.commands,
        });
    }

    #[cfg(test)]
    pub(super) fn emit_world(self, world: &mut World) {
        let Some(revision) = world.get::<Revision>(self.entity) else {
            return;
        };
        let document = revision.identity;
        self.emit(document, &mut world.commands());
        world.flush();
    }

    pub(super) fn new(entity: Entity, commands: Vec<EditCommand>) -> Self {
        Self { entity, commands }
    }

    fn accelerated_navigation(mut self, repeat: bool) -> Self {
        let _ = input::CommandBatch::from((&mut self.commands, repeat));
        self
    }

    fn remapped_for_note(mut self, blocks: &[NoteBlock], start_line: u32) -> Self {
        let _ = input::CommandBatch::from((&mut self.commands, blocks, start_line));
        self
    }
}

fn reapply_keymap_on_change(
    settings: Query<&EditorSettings>,
    mut q: Populated<(
        Entity,
        Edit,
        &mut EditorKeymap,
        &mut VimKeymap,
        Option<&FileViewport>,
    )>,
    mut commands: Commands,
) {
    let next = KeymapConfig::from(settings.iter().next());
    for (entity, mut edit, mut keymap, mut parser, viewport) in &mut q {
        if parser.applied_config.as_ref() == Some(&next) && keymap.0 == next.kind {
            continue;
        }
        let previous = parser
            .applied_config
            .as_ref()
            .map_or(keymap.0, |config| config.kind);
        *keymap = EditorKeymap(next.kind);
        *parser = VimKeymap::from(&next);
        if previous != next.kind {
            let _ = document::ModeChanged::from((&mut edit.core, EditMode::from(&next)));
        }
        if viewport.is_some() {
            commands.trigger(CursorRenderRequest::from(entity));
        }
    }
}

fn file_key(
    trigger: On<UiEvent<KeyStroke>>,
    documents: Query<&Revision, (With<Editor>, With<EditorKeymap>)>,
    app_keymaps: Query<&Keymap>,
    app_contexts: Query<&KeyContext>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let evt = &trigger.event().payload;
    if let (Ok(keymap), Ok(context), Some(pressed)) = (
        app_keymaps.single(),
        app_contexts.get(entity),
        KeyCombo::try_from(evt).ok(),
    ) && ScopedCommand::from((&KeymapView::from((keymap, context)), &pressed))
        .0
        .is_some()
    {
        return;
    }
    let Ok(revision) = documents.get(entity) else {
        return;
    };
    commands.trigger(input::KeyInputRequest {
        entity,
        document: revision.identity,
        input: KeyInput {
            key: evt.key.clone(),
            mods: Mods {
                ctrl: evt.mods.ctrl,
                alt: evt.mods.alt,
                shift: evt.mods.shift,
                meta: evt.mods.super_key,
            },
            repeat: evt.repeat,
        },
    });
}

fn file_text_input(
    trigger: On<UiEvent<DocumentTextInput>>,
    q: Query<(EditReadOnly, &FileDocumentRevision)>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let text = trigger.event().payload.text.clone();
    if text.is_empty() {
        return;
    }
    let Ok((edit, revision)) = q.get(entity) else {
        return;
    };
    if revision.0 != trigger.event().payload.revision {
        return;
    }
    if !matches!(edit.core.mode.value, EditMode::Insert | EditMode::Replace) {
        return;
    }
    commands.trigger(document::CommittedTextRequest {
        entity,
        document: Some(edit.core.revision.identity),
        text,
    });
}

fn file_property_edit(
    trigger: On<UiEvent<DocumentPropertyInput>>,
    q: Query<(EditReadOnly, &FileDocumentRevision)>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((edit, revision)) = q.get(entity) else {
        return;
    };
    if revision.0 != trigger.event().payload.revision {
        return;
    }
    if vmux_markdown::Parser::try_from(&edit.core.buffer.path).is_err() {
        return;
    }
    let text = edit.core.buffer.rope.to_string();
    let updated = match String::try_from(FrontmatterPropertyPatch(
        &trigger.event().payload.edit,
        &text,
    )) {
        Ok(updated) => updated,
        Err(message) => {
            commands.trigger(vmux_contract::FileUiStateWrite::from_event(
                entity,
                &FileErrorEvent {
                    message,
                    undecodable: false,
                },
            ));
            return;
        }
    };
    if updated == text {
        return;
    }
    commands.trigger(document::ReplaceTextRequest {
        entity,
        document: Some(edit.core.revision.identity),
        text: updated,
    });
}

fn run_submitted_ex_lines(
    mut submitted: PopulatedMessageReader<ExLineSubmitted>,
    children: Query<&Children>,
    q: Query<&Revision, (With<Editor>, With<EditorKeymap>)>,
    mut commands: Commands,
) {
    for message in submitted.read() {
        let Some(stack) = message.stack else {
            continue;
        };
        let Ok(kids) = children.get(stack) else {
            continue;
        };
        let Some(entity) = kids.iter().find(|child| q.contains(*child)) else {
            continue;
        };
        let Ok(revision) = q.get(entity) else {
            continue;
        };
        commands.trigger(input::ExInputRequest {
            entity,
            document: revision.identity,
            line: message.line.clone(),
        });
    }
}

fn file_find_request(
    trigger: On<UiEvent<DocumentFindInput>>,
    mut q: Query<(Edit, &mut FileFindState, &FileDocumentRevision)>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let request = trigger.event().payload.clone();
    let Ok((mut edit, mut state, revision)) = q.get_mut(entity) else {
        return;
    };
    if revision.0 != request.revision {
        return;
    }
    let changed = state.query != request.query
        || state.regex != request.regex
        || state.forward != request.forward;
    state.query.clone_from(&request.query);
    state.regex = request.regex;
    state.forward = request.forward;
    if request.done || request.query.is_empty() {
        let _ = document::SearchCleared::from(&mut edit.core);
        if request.done {
            commands.trigger(FileFindCloseRequest::from(entity));
        }
    } else if request.step {
        let _ = document::CaretMoved::from((
            &mut edit.core,
            Motion::SearchNext {
                reverse: request.reverse,
            },
        ));
    } else {
        let pattern = match request.regex {
            true => request.query.clone(),
            false => format!("\\V{}", request.query),
        };
        let _ = document::SearchSet::from((&mut edit.core, pattern, request.forward));
    }
    if changed && !request.done {
        commands.trigger(vmux_contract::FileUiStateWrite::from_event(
            entity,
            &FileFindEvent {
                open: state.open,
                forward: state.forward,
                query: state.query.clone(),
                regex: state.regex,
                revision: state.revision,
            },
        ));
    }
    commands.trigger(CursorRenderRequest::from(entity));
}

fn file_pointer(
    trigger: On<UiEvent<DocumentPointerInput>>,
    mut q: Query<(Edit, &EditorKeymap, &FileDocumentRevision)>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let p = trigger.event().payload;
    let Ok((mut edit, keymap, revision)) = q.get_mut(entity) else {
        return;
    };
    if revision.0 != p.revision {
        return;
    }
    let col = CellChar::from((&*edit.core.buffer, p.line as usize, p.col)).0;
    let at = BufferOffset::from((&edit.core.buffer, BufferCoords(p.line as usize, col))).0;
    if p.add {
        let _ = CaretToggled::from((&mut edit.core, at));
    } else if p.extend {
        let anchor = PrimarySelection::from(&*edit.core.carets).0.anchor;
        edit.core.carets.selections = vec![Selection { anchor, head: at }];
    } else {
        let _ = document::CaretsCollapsed::from(&mut edit.core);
        let _ = CaretSet::from((&mut edit.core, at));
    }
    if let Some(mode) = match (keymap.0, p.extend, edit.core.mode.value) {
        (KeymapKind::Vim, true, EditMode::Normal) => Some(EditMode::Visual),
        (
            KeymapKind::Vim,
            false,
            EditMode::Visual | EditMode::VisualLine | EditMode::VisualBlock,
        ) => Some(EditMode::Normal),
        _ => None,
    } {
        let _ = document::ModeChanged::from((&mut edit.core, mode));
    }
    if vmux_markdown::Parser::try_from(&edit.core.buffer.path).is_ok() {
        commands.entity(entity).remove::<NoteSent>();
    }
    commands.trigger(CursorRenderRequest::from(entity));
}

fn document_key(
    trigger: On<UiEvent<DocumentKeyInput>>,
    revisions: Query<&FileDocumentRevision>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let Ok(revision) = revisions.get(event.page) else {
        return;
    };
    if revision.0 != event.payload.revision {
        return;
    }
    commands.trigger(UiEvent {
        page: event.page,
        payload: event.payload.stroke.clone(),
    });
}

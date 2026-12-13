use crate::event::{
    DocumentFindInput, DocumentKeyInput, DocumentPointerInput, DocumentPropertyInput,
    DocumentTextInput,
};
use crate::host::editor::Editor;
use crate::host::editor::{Edit, EditReadOnly};
use bevy_app::prelude::*;
use bevy_app::prelude::{App, Plugin};
#[cfg(test)]
use bevy_cef::prelude::Browsers;
use bevy_ecs::prelude::*;
use bevy_ecs::prelude::{
    Commands, Component, Entity, EntityEvent, Message, MessageReader, MessageWriter, On, Query,
    Res, With,
};
use vmux_api::command_bar::ExRequest;
use vmux_api::editor::KeymapKind;
use vmux_api::input::KeyStroke;
use vmux_command::CommandInvocation;
use vmux_command::{CommandBarDismiss, CommandBarOpenRequest, WriteCommandBarRequests};
use vmux_command::{KeyCombo, KeyContext, Keymap, KeymapOps};
use vmux_ecs::event::*;
use vmux_ecs::{UiEvent, UiIpcEventPlugin};
use vmux_setting::AppSettings;

use crate::edit::{EditCommand, Motion, Selection};
use crate::host::explorer::{OpenEditorsDirty, OutlineDirty};
use crate::host::file_lifecycle::SelfWrites;
use crate::host::keymap::{EditorKeymap, KeymapConfig};
use crate::host::language::{LspEditDirty, WikiCompletionRequest};
use crate::host::markdown::ParsedNote;
use crate::host::note::NoteSent;
use crate::host::viewport::{CursorRenderRequest, FileViewport, FoldsDirty, ViewportRenderRequest};
use crate::keymap::{KeyInput, Mods};
use vmux_ecs::scroll::ScrollWindow;

pub(super) use execution::{ClipboardHandle, EditExecutionPlugin};

pub(crate) mod document;
pub(crate) mod effects;
mod execution;
pub(crate) mod input;
mod projection;
#[cfg(test)]
mod tests;

pub(super) struct EditorPlugin;

impl Plugin for EditorPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(EditExecutionPlugin)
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
            .add_systems(Update, open_ex.in_set(WriteCommandBarRequests))
            .add_observer(file_key)
            .add_observer(document_key)
            .add_observer(file_text_input)
            .add_observer(file_pointer)
            .add_systems(
                Update,
                (
                    reapply_keymap_on_change,
                    run_submitted_ex_lines.in_set(super::file_writes::FileWriteSet),
                ),
            )
            .add_observer(open_file_find)
            .add_observer(close_file_find)
            .add_observer(file_find_request)
            .add_observer(file_property_edit)
            .add_observer(submit_ex);
    }
}

#[vmux_command::command(message)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
struct OpenExRequest;

impl TryFrom<&CommandInvocation> for OpenExRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        (invocation.id == "browser_open_ex_bar")
            .then_some(Self)
            .ok_or(())
    }
}

#[derive(Message, Clone)]
pub(super) struct ExLineSubmitted {
    pub(super) stack: Option<Entity>,
    pub(super) line: String,
}

fn open_ex(
    mut requests: MessageReader<OpenExRequest>,
    mut open: MessageWriter<CommandBarOpenRequest>,
) {
    if requests.read().count() > 0 {
        open.write(CommandBarOpenRequest::query(":"));
    }
}

fn submit_ex(
    trigger: On<UiEvent<ExRequest>>,
    focus: vmux_layout::stack::FocusedStack,
    mut submitted: MessageWriter<ExLineSubmitted>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    submitted.write(ExLineSubmitted {
        stack: focus.stack,
        line: trigger.event().payload.line.clone(),
    });
    commands.trigger(CommandBarDismiss::new(webview, true));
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
    entity: Entity,
    forward: bool,
}

impl FileFindOpenRequest {
    pub(crate) fn new(entity: Entity, forward: bool) -> Self {
        Self { entity, forward }
    }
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
    settings: Option<Res<AppSettings>>,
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
        .as_deref()
        .is_some_and(|settings| settings.editor.keymap == KeymapKind::Vim);
    state.revision = state.revision.wrapping_add(1).max(1);
    commands.trigger(vmux_ecs::FileUiStateWrite::from_event(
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
    commands.trigger(vmux_ecs::FileUiStateWrite::from_event(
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
        let Some(revision) = world.get::<crate::edit::document::Revision>(self.entity) else {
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
        let input = input::KeyInputRequest {
            entity: self.entity,
            document: uuid::Uuid::nil(),
            input: KeyInput {
                key: String::new(),
                mods: Mods::default(),
                repeat,
            },
        };
        self.commands = input::SyntaxInput::accelerated(&input, self.commands);
        self
    }

    fn remapped_for_note(mut self, blocks: &[NoteBlock], start_line: u32) -> Self {
        let input = input::KeyInputRequest {
            entity: self.entity,
            document: uuid::Uuid::nil(),
            input: KeyInput {
                key: String::new(),
                mods: Mods::default(),
                repeat: false,
            },
        };
        self.commands = input::SyntaxInput::remapped(&input, self.commands, blocks, start_line);
        self
    }
}

fn reapply_keymap_on_change(
    settings: Option<Res<AppSettings>>,
    mut q: Query<(
        Entity,
        Edit,
        &mut EditorKeymap,
        &mut crate::keymap::vim::VimKeymap,
        Option<&FileViewport>,
    )>,
    mut commands: Commands,
) {
    let next = KeymapConfig::resolve(settings.as_deref());
    for (entity, mut edit, mut keymap, mut parser, viewport) in &mut q {
        if parser.applied_config.as_ref() == Some(&next) && keymap.0 == next.kind() {
            continue;
        }
        let previous = parser
            .applied_config
            .as_ref()
            .map_or(keymap.0, KeymapConfig::kind);
        *keymap = next.keymap();
        *parser = next.parser();
        if previous != next.kind() {
            edit.core.set_mode(next.initial_mode());
        }
        if viewport.is_some() {
            commands.trigger(CursorRenderRequest::new(entity));
        }
    }
}

#[derive(bevy_ecs::system::SystemParam)]
struct PreviewAccess<'w, 's> {
    checkout: crate::host::navigation::CheckoutContext<'w, 's>,
    previews: Query<'w, 's, (), With<crate::host::navigation::CheckoutPreview>>,
}
impl PreviewAccess<'_, '_> {
    fn read_only(&self, entity: Entity, path: &std::path::Path) -> bool {
        self.previews.contains(entity) || self.checkout.preview(entity, path).is_some()
    }
}

fn file_key(
    trigger: On<UiEvent<KeyStroke>>,
    documents: Query<&crate::edit::document::Revision, (With<Editor>, With<EditorKeymap>)>,
    app_keymaps: Query<&Keymap>,
    app_contexts: Query<&KeyContext>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let evt = &trigger.event().payload;
    if let (Ok(keymap), Ok(context), Some(pressed)) = (
        app_keymaps.single(),
        app_contexts.get(entity),
        KeyCombo::from_stroke(evt),
    ) && KeymapOps(keymap)
        .in_context(context)
        .scoped(&pressed)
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
    q: Query<(EditReadOnly, &crate::host::editor::FileDocumentRevision)>,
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
    if !edit.core.mode.value.accepts_text() {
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
    q: Query<(EditReadOnly, &crate::host::editor::FileDocumentRevision)>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((edit, revision)) = q.get(entity) else {
        return;
    };
    if revision.0 != trigger.event().payload.revision {
        return;
    }
    if !ParsedNote::supports(&edit.core.buffer.path) {
        return;
    }
    let text = crate::host::edit::buffer::TextBufferOps(edit.core.buffer).text();
    let updated = match vmux_knowledge::Frontmatter::from(text.as_str())
        .apply(&trigger.event().payload.edit)
    {
        Ok(updated) => updated,
        Err(message) => {
            commands.trigger(vmux_ecs::FileUiStateWrite::from_event(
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
    mut submitted: MessageReader<ExLineSubmitted>,
    children: Query<&Children>,
    q: Query<&crate::edit::document::Revision, (With<Editor>, With<EditorKeymap>)>,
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
    mut q: Query<(
        Edit,
        &mut FileFindState,
        &crate::host::editor::FileDocumentRevision,
    )>,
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
        edit.core.clear_search();
        if request.done {
            commands.trigger(FileFindCloseRequest::from(entity));
        }
    } else if request.step {
        edit.core.move_caret(Motion::SearchNext {
            reverse: request.reverse,
        });
    } else {
        let pattern = match request.regex {
            true => request.query.clone(),
            false => format!("\\V{}", request.query),
        };
        edit.core.set_search(pattern, request.forward);
    }
    if changed && !request.done {
        commands.trigger(vmux_ecs::FileUiStateWrite::from_event(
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
    commands.trigger(CursorRenderRequest::new(entity));
}

fn file_pointer(
    trigger: On<UiEvent<DocumentPointerInput>>,
    mut q: Query<(
        Edit,
        &EditorKeymap,
        &mut crate::keymap::vim::VimKeymap,
        &crate::host::editor::FileDocumentRevision,
    )>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let p = trigger.event().payload;
    let Ok((mut edit, keymap, mut parser, revision)) = q.get_mut(entity) else {
        return;
    };
    if revision.0 != p.revision {
        return;
    }
    let col = edit.core.char_at_cell(p.line as usize, p.col);
    let at = crate::host::edit::buffer::TextBufferOps(&edit.core.buffer)
        .coords_to_char(p.line as usize, col);
    if p.add {
        edit.core.toggle_caret(at);
    } else if p.extend {
        let anchor = edit.core.primary().anchor;
        edit.core.carets.selections = vec![Selection { anchor, head: at }];
    } else {
        edit.core.collapse_carets();
        edit.core.set_caret(at);
    }
    if let Some(EditCommand::SetMode(mode)) = match keymap.0 {
        KeymapKind::Vim => {
            crate::keymap::vim::VimKeymapMut(&mut parser).pointer(edit.core.mode.value, p.extend)
        }
        KeymapKind::Vscode => None,
    } {
        edit.core.set_mode(mode);
    }
    if ParsedNote::supports(&edit.core.buffer.path) {
        commands.entity(entity).remove::<NoteSent>();
    }
    commands.trigger(CursorRenderRequest::new(entity));
}

fn document_key(
    trigger: On<UiEvent<DocumentKeyInput>>,
    revisions: Query<&crate::host::editor::FileDocumentRevision>,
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

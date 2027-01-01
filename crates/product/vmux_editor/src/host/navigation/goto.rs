use std::mem;
use std::path::PathBuf;
use vmux_ecs::{Dirty, UiEvent};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_cef::prelude::{Browsers, can_emit_to};
use vmux_contract::event::{FileErrorEvent, FileOpenEvent, KnowledgeLinkOpen, RecordVisitRequest};
use vmux_contract::knowledge::{CreateKnowledgeNoteRequest, KnowledgeNoteCreated};
use vmux_ecs::PageMetadata;
use vmux_ecs::time::Deadline;

use super::{FileVisit, Navigated, PendingGoto, Resume};
use crate::edit::Selection;
use crate::host::edit::buffer::{BufferCoords, BufferOffset};
use crate::host::edit::core::CaretSet;
use crate::host::editor::{
    Edit, EditorBundle, FileDocumentRevision, FileNavigateRequest, FileView, FileViewPath,
};
use crate::host::explorer::OutlineRows;
use crate::host::file_lifecycle::{FileBuffer, FileDir, FileLoadTask, ForcedEncoding};
use crate::host::keymap::{EditorKeymap, KeymapConfig};
use crate::host::language::LspChangeElapsed;
use crate::host::media::FileMedia;
use crate::host::note::{NoteRevealLine, NoteSent};
use crate::host::parked_edits::{
    Parked, ParkedBuffer, RestoreSavedParkedBuffer, RetainParkedBuffer, SelectedParkedBuffer,
};
use crate::host::status::{DocumentRenderRequest, FileInitialMetaSent};
use crate::host::viewport::{
    AutoscrollTarget, CursorRenderRequest, FileViewport, ViewportRenderRequest, ViewportScrollDelta,
};
use crate::lsp::manager::{
    LintRan, LspDocumentCloseRequest, LspGoto, LspLine, LspOpened, OriginCurrent,
};
use crate::rope::{LineCount, LineSlice};
use vmux_lsp::Lookup;
use vmux_path::LinkMetadata;

pub(super) struct GotoPlugin;

impl Plugin for GotoPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(file_open)
            .add_observer(knowledge_link_open)
            .add_observer(knowledge_note_created)
            .add_observer(apply_file)
            .add_observer(retain)
            .add_observer(resume)
            .add_systems(Update, (apply, apply_pending));
    }
}

fn file_open(
    trigger: On<UiEvent<FileOpenEvent>>,
    mut visits: MessageWriter<RecordVisitRequest>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let path = PathBuf::from(&trigger.event().payload.path);
    if let Some(visit) = Option::<RecordVisitRequest>::from(FileVisit(&path)) {
        visits.write(visit);
    }
    commands.trigger(FileNavigateRequest {
        entity,
        path,
        top_line: 0,
        page_url: None,
    });
}

fn apply_file(
    trigger: On<FileNavigateRequest>,
    mut views: Query<(
        &mut FileView,
        &mut FileDocumentRevision,
        &mut FileViewport,
        &mut PageMetadata,
    )>,
    mut lsp_closes: Option<MessageWriter<LspDocumentCloseRequest>>,
    settings: Query<&crate::EditorSettings>,
    mut commands: Commands,
) {
    let request = trigger.event();
    let Ok((mut view, mut revision, mut viewport, mut metadata)) = views.get_mut(request.entity)
    else {
        return;
    };
    let previous = FileView::from((&mut *view, &mut *revision, request.path.clone())).path;
    if let Some(lsp_closes) = lsp_closes.as_mut() {
        lsp_closes.write(LspDocumentCloseRequest {
            path: previous.clone(),
            owner: request.entity,
        });
    }
    metadata.title = FileViewPath(&view.path).to_string();
    metadata.icon = vmux_api::PageIcon::from(FileViewPath(&view.path));
    metadata.url = String::from(FileViewPath(&view.path));
    if let Some(page_url) = &request.page_url {
        metadata.title.clone_from(page_url);
        metadata.url.clone_from(page_url);
        metadata.icon = vmux_api::PageIcon::None;
    }
    viewport.top_row = request.top_line;
    let entity = request.entity;
    let requested = request.path.clone();
    let resumed_keymap = EditorKeymap(KeymapConfig::from(settings.iter().next()).kind);
    commands
        .entity(entity)
        .remove::<FileDir>()
        .remove::<FileBuffer>()
        .remove::<FileMedia>()
        .remove::<FileLoadTask>()
        .remove::<EditorKeymap>()
        .remove::<NoteSent>()
        .remove::<Dirty<LspChangeElapsed>>()
        .remove::<LspChangeElapsed>()
        .remove::<Deadline<LspChangeElapsed>>()
        .remove::<FileInitialMetaSent>()
        .remove::<LspOpened>()
        .remove::<LintRan>();
    commands.queue(move |world: &mut World| {
        let Ok(mut document) = world.get_entity_mut(entity) else {
            return;
        };
        if document
            .get::<FileView>()
            .is_none_or(|view| view.path != requested)
        {
            return;
        }
        let previous = document.take::<(EditorBundle, vmux_git::DiffSource)>();
        let previous = previous.map(|(edit, diff)| world.spawn((edit, diff, ChildOf(entity))).id());
        let keymap = world.spawn((resumed_keymap, ChildOf(entity))).id();
        world.trigger(Navigated {
            entity,
            path: requested,
            keymap,
            previous,
        });
    });
}

fn retain(mut request: On<Navigated>, mut commands: Commands) {
    let request = request.event_mut();
    if let Some(buffer) = request.previous.take() {
        commands.queue(RetainParkedBuffer {
            owner: request.entity,
            incoming: buffer,
        });
    }
    commands.trigger(Resume {
        entity: request.entity,
        path: mem::take(&mut request.path),
        keymap: request.keymap,
    });
}

fn resume(
    request: On<Resume>,
    views: Query<(&FileView, Option<&ForcedEncoding>, Option<&Children>)>,
    keymaps: Query<(), With<EditorKeymap>>,
    parked: Query<ParkedBuffer, With<Parked>>,
    mut commands: Commands,
) {
    let available = match views.get(request.entity) {
        Ok((view, forced, children)) => (view.path == request.path
            && forced.is_none_or(|forced| forced.path != request.path))
        .then_some(children),
        Err(_) => None,
    };
    let resumed = if let Some(children) = available
        && keymaps.contains(request.keymap)
    {
        match SelectedParkedBuffer::from((children, request.path.as_path(), &parked)).0 {
            Ok(Some(entity)) => {
                commands.queue(RestoreSavedParkedBuffer {
                    owner: request.entity,
                    entity,
                    keymap: request.keymap,
                });
                true
            }
            Err(stale) => {
                commands.entity(stale).despawn();
                false
            }
            Ok(None) => false,
        }
    } else {
        false
    };
    commands.entity(request.keymap).despawn();
    if !resumed {
        return;
    }
    if vmux_markdown::Parser::try_from(&request.path).is_ok() {
        commands
            .entity(request.entity)
            .insert(Dirty::<OutlineRows>::default());
    }
    commands.trigger(DocumentRenderRequest::from(request.entity));
}

fn knowledge_link_open(
    trigger: On<UiEvent<KnowledgeLinkOpen>>,
    mut goto: MessageWriter<LspGoto>,
    mut visits: MessageWriter<RecordVisitRequest>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let request = &trigger.event().payload;
    let root = vmux_profile::Paths::current().config().join("knowledge");
    let requested = PathBuf::from(&request.path);
    if request.create {
        commands.trigger(CreateKnowledgeNoteRequest {
            entity,
            path: requested,
            title: request.title.clone(),
            line: request.line,
        });
        return;
    }
    let Ok(root) = root.canonicalize() else {
        return;
    };
    if LinkMetadata::try_from(requested.as_path())
        .is_ok_and(|metadata| metadata.0.file_type().is_symlink())
    {
        return;
    }
    let Ok(path) = requested.canonicalize() else {
        return;
    };
    if !path.starts_with(root) {
        return;
    }
    if let Some(line) = request.line {
        commands.entity(entity).insert(NoteRevealLine(line));
    }
    if let Some(visit) = Option::<RecordVisitRequest>::from(FileVisit(&path)) {
        visits.write(visit);
    }
    goto.write(LspGoto {
        entity,
        path,
        line: request.line.unwrap_or(0),
        utf16_col: 0,
        origin: None,
    });
}

fn knowledge_note_created(
    trigger: On<KnowledgeNoteCreated>,
    mut goto: MessageWriter<LspGoto>,
    mut visits: MessageWriter<RecordVisitRequest>,
    views: Query<(), With<FileView>>,
    browsers: Option<NonSend<Browsers>>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let event = trigger.event();
    let path = match &event.result {
        Ok(path) => path.clone(),
        Err(error) => {
            if views.contains(entity)
                && browsers
                    .as_deref()
                    .is_some_and(|browsers| can_emit_to(browsers, &entity))
            {
                commands.trigger(vmux_contract::FileUiStateWrite::from_event(
                    entity,
                    &FileErrorEvent {
                        message: error.clone(),
                        undecodable: false,
                    },
                ));
            }
            return;
        }
    };
    if let Some(line) = event.line {
        commands.entity(entity).insert(NoteRevealLine(line));
    }
    if let Some(visit) = Option::<RecordVisitRequest>::from(FileVisit(&path)) {
        visits.write(visit);
    }
    goto.write(LspGoto {
        entity,
        path,
        line: event.line.unwrap_or(0),
        utf16_col: 0,
        origin: None,
    });
}

fn apply(
    mut messages: PopulatedMessageReader<LspGoto>,
    mut views: Query<(Edit, &mut FileViewport, &FileView)>,
    lookup: Lookup,
    If(browsers): If<NonSend<Browsers>>,
    mut commands: Commands,
) {
    for goto in messages.read() {
        let Ok((mut edit, mut viewport, view)) = views.get_mut(goto.entity) else {
            continue;
        };
        if goto.origin.is_some_and(|origin| {
            origin.owner != goto.entity
                || !OriginCurrent::from((
                    &origin,
                    view.path.as_path(),
                    edit.core.revision.content,
                    &lookup,
                ))
                .0
        }) {
            continue;
        }
        if vmux_path::PathIdentity::resolve(&view.path)
            == vmux_path::PathIdentity::resolve(&goto.path)
        {
            let line = (goto.line as usize)
                .min(LineCount::from(&edit.core.buffer.rope).0.saturating_sub(1));
            let line_text = LineSlice::from((&edit.core.buffer.rope, line))
                .0
                .into_iter()
                .filter(|character| *character != '\n' && *character != '\r')
                .collect::<String>();
            let lsp_line = LspLine::from(line_text);
            let mut utf16 = 0u32;
            let mut character_column = 0u32;
            for character in lsp_line.as_ref().chars() {
                if utf16 >= goto.utf16_col {
                    break;
                }
                utf16 += character.len_utf16() as u32;
                character_column += 1;
            }
            let caret = BufferOffset::from((
                &edit.core.buffer,
                BufferCoords(line, character_column as usize),
            ))
            .0;
            let _ = CaretSet::from((&mut edit.core, caret));
            if let Some(top) = AutoscrollTarget::from((&*viewport, &mut edit)).0
                && let Some(scroll) = ViewportScrollDelta::from((&mut *viewport, top)).0
                && can_emit_to(&browsers, &goto.entity)
            {
                commands.trigger(vmux_contract::FileUiStateWrite::from_event(
                    goto.entity,
                    &scroll,
                ));
            }
            edit.core.viewport.top_row = viewport.top_row;
            commands.trigger(ViewportRenderRequest::from(goto.entity));
            commands.trigger(CursorRenderRequest::from(goto.entity));
            continue;
        }
        commands.trigger(FileNavigateRequest {
            entity: goto.entity,
            path: goto.path.clone(),
            top_line: 0,
            page_url: None,
        });
        commands.entity(goto.entity).insert(PendingGoto {
            line: goto.line,
            utf16_col: goto.utf16_col,
            select_end_col: None,
        });
    }
}

fn apply_pending(
    mut views: Populated<(Entity, Edit, &mut FileViewport, &PendingGoto), With<FileView>>,
    If(browsers): If<NonSend<Browsers>>,
    mut commands: Commands,
) {
    for (entity, mut edit, mut viewport, pending) in &mut views {
        let line = (pending.line as usize)
            .min(LineCount::from(&edit.core.buffer.rope).0.saturating_sub(1));
        let line_text = LineSlice::from((&edit.core.buffer.rope, line))
            .0
            .into_iter()
            .filter(|character| *character != '\n' && *character != '\r')
            .collect::<String>();
        let lsp_line = LspLine::from(line_text);
        let mut utf16 = 0u32;
        let mut start = 0usize;
        for character in lsp_line.as_ref().chars() {
            if utf16 >= pending.utf16_col {
                break;
            }
            utf16 += character.len_utf16() as u32;
            start += 1;
        }
        let caret = BufferOffset::from((&edit.core.buffer, BufferCoords(line, start))).0;
        let _ = CaretSet::from((&mut edit.core, caret));
        if let Some(top) = AutoscrollTarget::from((&*viewport, &mut edit)).0
            && let Some(scroll) = ViewportScrollDelta::from((&mut *viewport, top)).0
            && can_emit_to(&browsers, &entity)
        {
            commands.trigger(vmux_contract::FileUiStateWrite::from_event(entity, &scroll));
        }
        edit.core.viewport.top_row = viewport.top_row;
        if let Some(end_utf16_target) = pending.select_end_col {
            let mut end_utf16 = 0u32;
            let mut end = 0usize;
            for character in lsp_line.as_ref().chars() {
                if end_utf16 >= end_utf16_target {
                    break;
                }
                end_utf16 += character.len_utf16() as u32;
                end += 1;
            }
            let head = BufferOffset::from((&edit.core.buffer, BufferCoords(line, end))).0;
            edit.core.carets.selections = vec![Selection {
                anchor: caret,
                head,
            }];
        }
        commands.trigger(ViewportRenderRequest::from(entity));
        commands.trigger(CursorRenderRequest::from(entity));
        commands.entity(entity).remove::<PendingGoto>();
    }
}

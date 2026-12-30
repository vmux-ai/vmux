use std::path::PathBuf;
use vmux_ecs::{Dirty, UiEvent};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_cef::prelude::Browsers;
use vmux_contract::event::{FileErrorEvent, FileOpenEvent, KnowledgeLinkOpen, RecordVisitRequest};
use vmux_ecs::PageMetadata;

use super::{FileVisit, Navigated, PendingGoto, Resume};
use crate::edit::Selection;
use crate::host::editor::{Edit, FileDocumentRevision, FileNavigateRequest, FileView};
use crate::host::file_lifecycle::{FileBuffer, FileDir, ForcedEncoding};
use crate::host::keymap::EditorKeymap;
use crate::host::media::FileMedia;
use crate::host::note::{NoteRevealLine, NoteSent};
use crate::host::parked_edits::{
    Parked, ParkedBuffer, RestoreSavedParkedBuffer, RetainParkedBuffer, SelectedParkedBuffer,
};
use crate::host::status::FileInitialMetaSent;
use crate::host::viewport::{CursorRenderRequest, FileViewport, ViewportRenderRequest};
use crate::lsp::manager::{LspGoto, LspLine, OriginCurrent};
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
    if let Some(visit) = FileVisit(&path).request() {
        visits.write(visit);
    }
    commands.trigger(FileNavigateRequest::new(entity, path, 0));
}

fn apply_file(
    trigger: On<FileNavigateRequest>,
    mut views: Query<(
        &mut FileView,
        &mut FileDocumentRevision,
        &mut FileViewport,
        &mut PageMetadata,
    )>,
    mut lsp_closes: Option<MessageWriter<crate::lsp::manager::LspDocumentCloseRequest>>,
    settings: Query<&crate::EditorSettings>,
    mut commands: Commands,
) {
    let request = trigger.event();
    let Ok((mut view, mut revision, mut viewport, mut metadata)) = views.get_mut(request.entity)
    else {
        return;
    };
    let previous = crate::host::editor::FilePathReplaced::from((
        &mut *view,
        &mut *revision,
        request.path.clone(),
    ))
    .0;
    if let Some(lsp_closes) = lsp_closes.as_mut() {
        lsp_closes.write(crate::lsp::manager::LspDocumentCloseRequest {
            path: previous.clone(),
            owner: request.entity,
        });
    }
    metadata.title = crate::host::editor::FileViewPath(&view.path).page_title();
    metadata.icon = crate::host::editor::FileViewPath(&view.path).page_icon();
    metadata.url = crate::host::editor::FileViewPath(&view.path).url();
    if let Some(page_url) = &request.page_url {
        metadata.title.clone_from(page_url);
        metadata.url.clone_from(page_url);
        metadata.icon = vmux_api::PageIcon::None;
    }
    viewport.top_row = request.top_line;
    let entity = request.entity;
    let requested = request.path.clone();
    let resumed_keymap =
        crate::host::keymap::KeymapConfig::resolve(settings.iter().next()).keymap();
    commands
        .entity(entity)
        .remove::<FileDir>()
        .remove::<FileBuffer>()
        .remove::<FileMedia>()
        .remove::<crate::host::file_lifecycle::FileLoadTask>()
        .remove::<EditorKeymap>()
        .remove::<NoteSent>()
        .remove::<Dirty<crate::host::language::LspChangeElapsed>>()
        .remove::<crate::host::language::LspChangeElapsed>()
        .remove::<vmux_ecs::time::Deadline<crate::host::language::LspChangeElapsed>>()
        .remove::<FileInitialMetaSent>()
        .remove::<crate::lsp::manager::LspOpened>()
        .remove::<crate::lsp::manager::LintRan>();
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
        let previous = document.take::<(crate::host::editor::EditorBundle, vmux_git::DiffSource)>();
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
        path: std::mem::take(&mut request.path),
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
    if crate::host::markdown::ParsedNote::supports(&request.path) {
        commands
            .entity(request.entity)
            .insert(Dirty::<crate::host::explorer::OutlineRows>::new());
    }
    commands.trigger(crate::host::status::DocumentRenderRequest::from(
        request.entity,
    ));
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
        commands.trigger(vmux_contract::knowledge::CreateKnowledgeNoteRequest {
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
    if let Some(visit) = FileVisit(&path).request() {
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
    trigger: On<vmux_contract::knowledge::KnowledgeNoteCreated>,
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
                    .is_some_and(|browsers| browsers.can_emit_to(&entity))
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
    if let Some(visit) = FileVisit(&path).request() {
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
            let character_column = LspLine::new(line_text).char_col(goto.utf16_col);
            let caret = crate::host::edit::buffer::BufferOffset::from((
                &edit.core.buffer,
                crate::host::edit::buffer::BufferCoords(line, character_column as usize),
            ))
            .0;
            edit.core.set_caret(caret);
            if let Some(top) =
                super::super::viewport::AutoscrollTarget::from((&*viewport, &mut edit)).0
                && let Some(scroll) =
                    super::super::viewport::ViewportScrollDelta::from((&mut *viewport, top)).0
                && browsers.can_emit_to(&goto.entity)
            {
                commands.trigger(vmux_contract::FileUiStateWrite::from_event(
                    goto.entity,
                    &scroll,
                ));
            }
            edit.core.viewport.top_row = viewport.top_row;
            commands.trigger(ViewportRenderRequest::new(goto.entity));
            commands.trigger(CursorRenderRequest::from(goto.entity));
            continue;
        }
        commands.trigger(FileNavigateRequest::new(goto.entity, goto.path.clone(), 0));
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
        let lsp_line = LspLine::new(line_text);
        let start = lsp_line.char_col(pending.utf16_col) as usize;
        let caret = crate::host::edit::buffer::BufferOffset::from((
            &edit.core.buffer,
            crate::host::edit::buffer::BufferCoords(line, start),
        ))
        .0;
        edit.core.set_caret(caret);
        if let Some(top) = super::super::viewport::AutoscrollTarget::from((&*viewport, &mut edit)).0
            && let Some(scroll) =
                super::super::viewport::ViewportScrollDelta::from((&mut *viewport, top)).0
            && browsers.can_emit_to(&entity)
        {
            commands.trigger(vmux_contract::FileUiStateWrite::from_event(entity, &scroll));
        }
        edit.core.viewport.top_row = viewport.top_row;
        if let Some(end) = pending.select_end_col {
            let end = lsp_line.char_col(end) as usize;
            let head = crate::host::edit::buffer::BufferOffset::from((
                &edit.core.buffer,
                crate::host::edit::buffer::BufferCoords(line, end),
            ))
            .0;
            edit.core.carets.selections = vec![Selection {
                anchor: caret,
                head,
            }];
        }
        commands.trigger(ViewportRenderRequest::new(entity));
        commands.trigger(CursorRenderRequest::from(entity));
        commands.entity(entity).remove::<PendingGoto>();
    }
}

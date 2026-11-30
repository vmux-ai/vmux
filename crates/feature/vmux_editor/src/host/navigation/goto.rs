use std::path::PathBuf;

use bevy::prelude::*;
use bevy_cef::prelude::UiInput;
use vmux_ecs::PageMetadata;
use vmux_ecs::event::{FileErrorEvent, FileOpenEvent, KnowledgeLinkOpen};

use super::{FileVisitRecorder, GotoActions, Navigated, PendingGoto, Resume};
use crate::edit::Selection;
use crate::host::editor::{Edit, FileDocumentRevision, FileNavigateRequest, FileView};
use crate::host::file_lifecycle::{FileBuffer, FileDir};
use crate::host::media::FileMedia;
use crate::host::note::{NoteRevealLine, NoteSent};
use crate::host::parked_edits::Buffers;
use crate::host::status::FileInitialMetaSent;
use crate::host::viewport::{CursorRenderRequest, FileViewport, ViewportRenderRequest};
use crate::lsp::manager::LspLine;

pub(super) struct GotoPlugin;

impl Plugin for GotoPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(file_open)
            .add_observer(knowledge_link_open)
            .add_observer(apply_file)
            .add_observer(retain)
            .add_observer(resume)
            .add_systems(Update, (apply, apply_pending));
    }
}

fn file_open(
    trigger: On<UiInput<FileOpenEvent>>,
    mut visits: FileVisitRecorder,
    mut commands: Commands,
) {
    let entity = trigger.event().webview;
    let path = PathBuf::from(&trigger.event().payload.path);
    visits.record(&path);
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
    settings: Option<Res<vmux_setting::AppSettings>>,
    mut commands: Commands,
) {
    let request = trigger.event();
    let Ok((mut view, mut revision, mut viewport, mut metadata)) = views.get_mut(request.entity)
    else {
        return;
    };
    let previous = view.replace_path(request.path.clone(), &mut revision);
    if let Some(lsp_closes) = lsp_closes.as_mut() {
        lsp_closes.write(crate::lsp::manager::LspDocumentCloseRequest {
            path: previous.clone(),
            owner: request.entity,
        });
    }
    metadata.title = view.page_title();
    metadata.icon = view.page_icon();
    metadata.url = view.url();
    if let Some(page_url) = &request.page_url {
        metadata.title.clone_from(page_url);
        metadata.url.clone_from(page_url);
        metadata.icon = vmux_api::PageIcon::None;
    }
    viewport.top_row = request.top_line;
    let entity = request.entity;
    let requested = request.path.clone();
    let resumed_keymap = crate::host::keymap::KeymapConfig::resolve(settings.as_deref()).keymap();
    commands
        .entity(entity)
        .remove::<FileDir>()
        .remove::<FileBuffer>()
        .remove::<FileMedia>()
        .remove::<crate::host::file_lifecycle::FileLoadTask>()
        .remove::<crate::host::keymap::EditorKeymap>()
        .remove::<NoteSent>()
        .remove::<crate::host::language::LspEditDirty>()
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
        let previous =
            document.take::<(crate::host::editor::EditorBundle, vmux_git::GitDiffSource)>();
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

fn retain(mut request: On<Navigated>, mut buffers: Buffers, mut commands: Commands) {
    let request = request.event_mut();
    if let Some(buffer) = request.previous.take() {
        buffers.retain(request.entity, buffer);
    }
    commands.trigger(Resume {
        entity: request.entity,
        path: std::mem::take(&mut request.path),
        keymap: request.keymap,
    });
}

fn resume(
    request: On<Resume>,
    views: Query<(
        &FileView,
        Option<&crate::host::file_lifecycle::ForcedEncoding>,
    )>,
    mut buffers: Buffers,
    mut commands: Commands,
) {
    let available = match views.get(request.entity) {
        Ok((view, forced)) => {
            view.path == request.path && forced.is_none_or(|forced| forced.path != request.path)
        }
        Err(_) => false,
    };
    let resumed = available && buffers.resume_saved(request.entity, &request.path, request.keymap);
    commands.entity(request.keymap).despawn();
    if !resumed {
        return;
    }
    if crate::host::markdown::ParsedNote::supports(&request.path) {
        commands
            .entity(request.entity)
            .insert(crate::host::explorer::OutlineDirty);
    }
    commands.trigger(crate::host::status::DocumentRenderRequest::new(
        request.entity,
    ));
}

fn knowledge_link_open(
    trigger: On<UiInput<KnowledgeLinkOpen>>,
    mut goto: MessageWriter<crate::lsp::manager::LspGoto>,
    mut visits: FileVisitRecorder,
    browsers: crate::host::delivery::Surface,
    mut commands: Commands,
) {
    let entity = trigger.event().webview;
    let request = &trigger.event().payload;
    let root = vmux_knowledge::KnowledgeVault::user().into_root();
    let requested = PathBuf::from(&request.path);
    let path = if request.create {
        let Ok(relative) = requested.strip_prefix(&root) else {
            return;
        };
        if requested.exists() {
            let Ok(canonical_root) = root.canonicalize() else {
                return;
            };
            let Ok(metadata) = std::fs::symlink_metadata(&requested) else {
                return;
            };
            if metadata.file_type().is_symlink() || !metadata.is_file() {
                return;
            }
            let Ok(path) = requested.canonicalize() else {
                return;
            };
            if !path.starts_with(canonical_root) {
                return;
            }
            path
        } else {
            let relative = relative.to_string_lossy();
            match vmux_knowledge::KnowledgeVault::user().write_note(
                Some(&relative),
                &request.title,
                &format!("# {}", request.title),
            ) {
                Ok(path) => path,
                Err(error) => {
                    if browsers.can_emit_to(&entity) {
                        commands.trigger(vmux_ecs::FileUiStateWrite::from_event(
                            entity,
                            &FileErrorEvent {
                                message: error,
                                undecodable: false,
                            },
                        ));
                    }
                    return;
                }
            }
        }
    } else {
        let Ok(root) = root.canonicalize() else {
            return;
        };
        if std::fs::symlink_metadata(&requested)
            .is_ok_and(|metadata| metadata.file_type().is_symlink())
        {
            return;
        }
        let Ok(path) = requested.canonicalize() else {
            return;
        };
        if !path.starts_with(root) {
            return;
        }
        path
    };
    if let Some(line) = request.line {
        commands.entity(entity).insert(NoteRevealLine(line));
    }
    visits.record(&path);
    goto.write(crate::lsp::manager::LspGoto {
        entity,
        path,
        line: request.line.unwrap_or(0),
        utf16_col: 0,
        origin: None,
    });
}

#[allow(clippy::type_complexity)]
fn apply(
    mut messages: MessageReader<crate::lsp::manager::LspGoto>,
    mut view_params: ParamSet<(
        crate::lsp::manager::LspManager,
        Query<(Edit, &mut FileViewport, &mut FileView, &mut PageMetadata)>,
    )>,
    mut lsp_closes: Option<MessageWriter<crate::lsp::manager::LspDocumentCloseRequest>>,
    mut actions: GotoActions,
) {
    if !actions.browsers.available() {
        return;
    }
    for goto in messages.read() {
        if goto
            .origin
            .is_some_and(|origin| !view_params.p0().origin_current(&origin))
        {
            continue;
        }
        let mut views = view_params.p1();
        let Ok((mut edit, mut viewport, mut view, mut metadata)) = views.get_mut(goto.entity)
        else {
            continue;
        };
        if vmux_path::PathIdentity::resolve(&view.path)
            == vmux_path::PathIdentity::resolve(&goto.path)
        {
            actions.caret(
                goto.entity,
                &mut edit,
                goto.line,
                goto.utf16_col,
                &mut viewport,
            );
            actions
                .commands
                .trigger(ViewportRenderRequest::new(goto.entity));
            actions
                .commands
                .trigger(CursorRenderRequest::new(goto.entity));
            continue;
        }
        if let Some(lsp_closes) = lsp_closes.as_mut() {
            lsp_closes.write(crate::lsp::manager::LspDocumentCloseRequest {
                path: view.path.clone(),
                owner: goto.entity,
            });
        }
        metadata.title = goto
            .path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        metadata.url = url::Url::from_file_path(&goto.path)
            .map(|url| url.to_string())
            .unwrap_or_else(|_| format!("file://{}", goto.path.to_string_lossy()));
        view.path = goto.path.clone();
        viewport.top_row = 0;
        actions
            .commands
            .entity(goto.entity)
            .remove::<crate::host::editor::EditorBundle>()
            .remove::<vmux_git::GitDiffSource>()
            .remove::<FileBuffer>()
            .remove::<FileMedia>()
            .remove::<FileDir>()
            .remove::<NoteSent>()
            .remove::<FileInitialMetaSent>()
            .remove::<crate::lsp::manager::LspOpened>()
            .remove::<crate::lsp::manager::LintRan>()
            .insert(PendingGoto {
                line: goto.line,
                utf16_col: goto.utf16_col,
                select_end_col: None,
            });
    }
}

fn apply_pending(
    mut views: Query<(Entity, Edit, &mut FileViewport, &PendingGoto)>,
    mut actions: GotoActions,
) {
    if !actions.browsers.available() {
        return;
    }
    for (entity, mut edit, mut viewport, pending) in &mut views {
        actions.caret(
            entity,
            &mut edit,
            pending.line,
            pending.utf16_col,
            &mut viewport,
        );
        if let Some(end) = pending.select_end_col {
            let line = (pending.line as usize).min(edit.core.buffer.len_lines().saturating_sub(1));
            let line_text = edit
                .core
                .buffer
                .rope
                .line(line)
                .chars()
                .filter(|character| *character != '\n' && *character != '\r')
                .collect::<String>();
            let line_text = LspLine::new(line_text);
            let start = line_text.char_col(pending.utf16_col) as usize;
            let end = line_text.char_col(end) as usize;
            let anchor = edit.core.buffer.coords_to_char(line, start);
            let head = edit.core.buffer.coords_to_char(line, end);
            edit.core.carets.selections = vec![Selection { anchor, head }];
        }
        actions.commands.trigger(ViewportRenderRequest::new(entity));
        actions.commands.trigger(CursorRenderRequest::new(entity));
        actions.commands.entity(entity).remove::<PendingGoto>();
    }
}

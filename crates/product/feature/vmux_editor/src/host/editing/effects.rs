use super::document::Edited;
use super::*;
use crate::host::editor::FileView;
use crate::host::fold::FoldState;
use crate::host::language::LspChangeElapsed;
use crate::host::navigation::{CheckoutPreview, CheckoutTab, ReadOnlyPreview};
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::{Commands, Entity, EntityEvent, Has, NonSend, On, Query, With};
use vmux_cef::prelude::Browsers;
use vmux_contract::layout::tab::TabHierarchy;
use vmux_ecs::Dirty;
use vmux_git::RepoInfoCache;

pub(super) struct EffectsPlugin;

impl Plugin for EffectsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(save)
            .add_observer(paste)
            .add_observer(scroll)
            .add_observer(scroll_cursor)
            .add_observer(toggle)
            .add_observer(open)
            .add_observer(close)
            .add_observer(toggle_recursive)
            .add_observer(fold_all)
            .add_observer(unfold_all);
    }
}

#[derive(EntityEvent)]
pub(crate) struct SaveRequest {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) document: Option<uuid::Uuid>,
    pub(crate) encoding: Option<vmux_contract::event::FileEncoding>,
}

#[derive(EntityEvent)]
pub(crate) struct PasteRequest {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) document: Option<uuid::Uuid>,
}

#[derive(EntityEvent)]
pub(super) struct ScrollRequest {
    #[event_target]
    pub(super) entity: Entity,
    pub(super) document: Option<uuid::Uuid>,
    pub(super) lines: i32,
}

#[derive(EntityEvent)]
pub(super) struct ScrollCursorRequest {
    #[event_target]
    pub(super) entity: Entity,
    pub(super) document: Option<uuid::Uuid>,
    pub(super) placement: crate::edit::command::ScrollPlacement,
}

#[derive(EntityEvent)]
pub(super) struct FoldToggleRequest {
    #[event_target]
    pub(super) entity: Entity,
    pub(super) document: Option<uuid::Uuid>,
}

#[derive(EntityEvent)]
pub(crate) struct FoldOpenRequest {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) document: Option<uuid::Uuid>,
}

#[derive(EntityEvent)]
pub(crate) struct FoldCloseRequest {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) document: Option<uuid::Uuid>,
}

#[derive(EntityEvent)]
pub(super) struct FoldToggleRecursiveRequest {
    #[event_target]
    pub(super) entity: Entity,
    pub(super) document: Option<uuid::Uuid>,
}

#[derive(EntityEvent)]
pub(crate) struct FoldAllRequest {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) document: Option<uuid::Uuid>,
}

#[derive(EntityEvent)]
pub(crate) struct UnfoldAllRequest {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) document: Option<uuid::Uuid>,
}

fn save(
    trigger: On<SaveRequest>,
    mut views: Query<(Edit, Has<CheckoutPreview>), With<FileView>>,
    info: Query<&RepoInfoCache>,
    hierarchy: TabHierarchy,
    tabs: Query<CheckoutTab>,
    browsers: Option<NonSend<Browsers>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let entity = event.entity;
    let Ok((mut edit, has_preview)) = views.get_mut(entity) else {
        return;
    };
    if event
        .document
        .is_some_and(|id| id != edit.core.revision.identity)
        || ReadOnlyPreview::from((
            has_preview,
            entity,
            edit.core.buffer.path.as_path(),
            info.single().ok(),
            &hierarchy,
            &tabs,
        ))
        .0
    {
        return;
    }
    let path = edit.core.buffer.path.clone();
    let body = edit.core.buffer.rope.to_string();
    let encoding = event.encoding.unwrap_or(edit.core.buffer.encoding);
    let bytes = match (crate::encoding::Reencode { encoding }).applied(&body) {
        Ok(bytes) => bytes,
        Err(unmappable) => {
            tracing::warn!(path = %path.display(), "editor save refused: {unmappable}");
            if browsers
                .as_deref()
                .is_some_and(|browsers| browsers.can_emit_to(&entity))
            {
                commands.trigger(vmux_contract::FileUiStateWrite::from_event(
                    entity,
                    &FileErrorEvent {
                        message: format!("save failed: {unmappable}"),
                        undecodable: false,
                    },
                ));
            }
            return;
        }
    };
    match vmux_path::AtomicFile::write(&path, &bytes) {
        Ok(()) => {
            commands.trigger(vmux_ecs::watch::SuppressWatchPath::new(&path).with_author(entity));
            let encoding_changed = edit.core.buffer.encoding != encoding;
            edit.core.buffer.encoding = encoding;
            let was_dirty = edit.core.revision.dirty;
            edit.core.mark_saved();
            if was_dirty {
                commands.trigger(Edited {
                    cursor_changed: false,
                    entity,
                    document: edit.core.revision.identity,
                    outcome: crate::edit::EditOutcome {
                        dirty_changed: true,
                        ..Default::default()
                    },
                });
            }
            if (event.encoding.is_some() || encoding_changed)
                && browsers
                    .as_deref()
                    .is_some_and(|browsers| browsers.can_emit_to(&entity))
            {
                commands.trigger(vmux_contract::FileUiStateWrite::from_event(
                    entity,
                    &vmux_contract::event::FileEncodingEvent { encoding },
                ));
            }
            commands
                .entity(entity)
                .insert(Dirty::<LspChangeElapsed>::new())
                .remove::<crate::lsp::manager::LintRan>();
        }
        Err(e) => {
            tracing::warn!(path = %path.display(), "editor save failed: {e}");
            if browsers
                .as_deref()
                .is_some_and(|browsers| browsers.can_emit_to(&entity))
            {
                commands.trigger(vmux_contract::FileUiStateWrite::from_event(
                    entity,
                    &FileErrorEvent {
                        message: format!("save failed: {e}"),
                        undecodable: false,
                    },
                ));
            }
        }
    }
}

fn paste(
    trigger: On<PasteRequest>,
    documents: Query<&crate::edit::document::Revision>,
    clipboard: Query<&ClipboardHandle>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let Ok(revision) = documents.get(event.entity) else {
        return;
    };
    if event.document.is_some_and(|id| id != revision.identity) {
        return;
    }
    if !clipboard.iter().next().is_some_and(|handle| handle.0) {
        return;
    }
    let Some(text) = vmux_ecs::clipboard::Clipboard::read_text() else {
        return;
    };
    commands.trigger(super::document::PasteTextRequest {
        entity: event.entity,
        document: Some(revision.identity),
        text,
    });
}

fn scroll(
    trigger: On<ScrollRequest>,
    mut views: Query<(Edit, &mut FileViewport), With<FileView>>,
    browsers: Option<NonSend<Browsers>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let entity = event.entity;
    let Ok((mut edit, mut vp)) = views.get_mut(entity) else {
        return;
    };
    if event
        .document
        .is_some_and(|id| id != edit.core.revision.identity)
    {
        return;
    }
    let visible = edit.wrapped_view(&vp).total_rows();
    let target = (vp.top_row as i64 + event.lines as i64).clamp(0, u32::MAX as i64) as u32;
    let target = ScrollWindow::new(visible, target, vp.rows).top();
    if let Some(scroll) = crate::host::viewport::ViewportScrollDelta::from((&mut *vp, target)).0
        && browsers
            .as_deref()
            .is_some_and(|browsers| browsers.can_emit_to(&entity))
    {
        commands.trigger(vmux_contract::FileUiStateWrite::from_event(entity, &scroll));
    }
    edit.core.viewport.top_row = vp.top_row;
    if crate::host::viewport::ScrolledCursorMoved::from((&*vp, &mut edit)).0 {
        commands.trigger(CursorRenderRequest::from(entity));
    }
    commands.trigger(ViewportRenderRequest::new(entity));
}

fn scroll_cursor(
    trigger: On<ScrollCursorRequest>,
    mut views: Query<(Edit, &mut FileViewport), With<FileView>>,
    browsers: Option<NonSend<Browsers>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let entity = event.entity;
    let Ok((mut edit, mut vp)) = views.get_mut(entity) else {
        return;
    };
    if event
        .document
        .is_some_and(|id| id != edit.core.revision.identity)
    {
        return;
    }
    let cursor = edit.core.cursor_pos();
    let row = edit.wrapped_view(&vp).position(cursor.line, cursor.col).0;
    let rows = vp.rows.max(1) as u32;
    let target = match event.placement {
        crate::edit::command::ScrollPlacement::Top => row,
        crate::edit::command::ScrollPlacement::Center => row.saturating_sub(rows / 2),
        crate::edit::command::ScrollPlacement::Bottom => row.saturating_sub(rows - 1),
    };
    if let Some(scroll) = crate::host::viewport::ViewportScrollDelta::from((&mut *vp, target)).0
        && browsers
            .as_deref()
            .is_some_and(|browsers| browsers.can_emit_to(&entity))
    {
        commands.trigger(vmux_contract::FileUiStateWrite::from_event(entity, &scroll));
    }
    edit.core.viewport.top_row = vp.top_row;
    commands.trigger(ViewportRenderRequest::new(entity));
}

fn toggle(trigger: On<FoldToggleRequest>, mut views: Query<Edit>, mut commands: Commands) {
    let event = trigger.event();
    let entity = event.entity;
    let Ok(mut edit) = views.get_mut(entity) else {
        return;
    };
    if event
        .document
        .is_some_and(|id| id != edit.core.revision.identity)
    {
        return;
    }
    let line = edit.core.cursor_pos().line;
    let _ = crate::host::fold::FoldToggled::from((&mut *edit.folds, line));
    edit.sync_fold_view();
    if let Some(header) = crate::host::fold::HidingFoldHeader::from((&*edit.folds, line)).0 {
        let at = crate::host::edit::buffer::LineStart::from((&edit.core.buffer, header as usize)).0;
        edit.core.set_caret(at);
    }
    commands.entity(entity).insert(Dirty::<FoldState>::new());
    commands.trigger(ViewportRenderRequest::new(entity));
    commands.trigger(CursorRenderRequest::from(entity));
}

fn open(trigger: On<FoldOpenRequest>, mut views: Query<Edit>, mut commands: Commands) {
    let event = trigger.event();
    let entity = event.entity;
    let Ok(mut edit) = views.get_mut(entity) else {
        return;
    };
    if event
        .document
        .is_some_and(|id| id != edit.core.revision.identity)
    {
        return;
    }
    let line = edit.core.cursor_pos().line;
    let _ = crate::host::fold::FoldOpened::from((&mut *edit.folds, line));
    edit.sync_fold_view();
    if let Some(header) = crate::host::fold::HidingFoldHeader::from((&*edit.folds, line)).0 {
        let at = crate::host::edit::buffer::LineStart::from((&edit.core.buffer, header as usize)).0;
        edit.core.set_caret(at);
    }
    commands.entity(entity).insert(Dirty::<FoldState>::new());
    commands.trigger(ViewportRenderRequest::new(entity));
    commands.trigger(CursorRenderRequest::from(entity));
}

fn close(trigger: On<FoldCloseRequest>, mut views: Query<Edit>, mut commands: Commands) {
    let event = trigger.event();
    let entity = event.entity;
    let Ok(mut edit) = views.get_mut(entity) else {
        return;
    };
    if event
        .document
        .is_some_and(|id| id != edit.core.revision.identity)
    {
        return;
    }
    let line = edit.core.cursor_pos().line;
    let _ = crate::host::fold::FoldClosed::from((&mut *edit.folds, line));
    edit.sync_fold_view();
    if let Some(header) = crate::host::fold::HidingFoldHeader::from((&*edit.folds, line)).0 {
        let at = crate::host::edit::buffer::LineStart::from((&edit.core.buffer, header as usize)).0;
        edit.core.set_caret(at);
    }
    commands.entity(entity).insert(Dirty::<FoldState>::new());
    commands.trigger(ViewportRenderRequest::new(entity));
    commands.trigger(CursorRenderRequest::from(entity));
}

fn toggle_recursive(
    trigger: On<FoldToggleRecursiveRequest>,
    mut views: Query<Edit>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let entity = event.entity;
    let Ok(mut edit) = views.get_mut(entity) else {
        return;
    };
    if event
        .document
        .is_some_and(|id| id != edit.core.revision.identity)
    {
        return;
    }
    let line = edit.core.cursor_pos().line;
    let _ = crate::host::fold::FoldRecursiveToggled::from((&mut *edit.folds, line));
    edit.sync_fold_view();
    if let Some(header) = crate::host::fold::HidingFoldHeader::from((&*edit.folds, line)).0 {
        let at = crate::host::edit::buffer::LineStart::from((&edit.core.buffer, header as usize)).0;
        edit.core.set_caret(at);
    }
    commands.entity(entity).insert(Dirty::<FoldState>::new());
    commands.trigger(ViewportRenderRequest::new(entity));
    commands.trigger(CursorRenderRequest::from(entity));
}

fn fold_all(trigger: On<FoldAllRequest>, mut views: Query<Edit>, mut commands: Commands) {
    let event = trigger.event();
    let entity = event.entity;
    let Ok(mut edit) = views.get_mut(entity) else {
        return;
    };
    if event
        .document
        .is_some_and(|id| id != edit.core.revision.identity)
    {
        return;
    }
    let line = edit.core.cursor_pos().line;
    edit.folds.collapsed = edit.folds.regions.iter().map(|r| r.start).collect();
    edit.sync_fold_view();
    if let Some(header) = crate::host::fold::HidingFoldHeader::from((&*edit.folds, line)).0 {
        let at = crate::host::edit::buffer::LineStart::from((&edit.core.buffer, header as usize)).0;
        edit.core.set_caret(at);
    }
    commands.entity(entity).insert(Dirty::<FoldState>::new());
    commands.trigger(ViewportRenderRequest::new(entity));
    commands.trigger(CursorRenderRequest::from(entity));
}

fn unfold_all(trigger: On<UnfoldAllRequest>, mut views: Query<Edit>, mut commands: Commands) {
    let event = trigger.event();
    let entity = event.entity;
    let Ok(mut edit) = views.get_mut(entity) else {
        return;
    };
    if event
        .document
        .is_some_and(|id| id != edit.core.revision.identity)
    {
        return;
    }
    let line = edit.core.cursor_pos().line;
    edit.folds.collapsed.clear();
    edit.sync_fold_view();
    if let Some(header) = crate::host::fold::HidingFoldHeader::from((&*edit.folds, line)).0 {
        let at = crate::host::edit::buffer::LineStart::from((&edit.core.buffer, header as usize)).0;
        edit.core.set_caret(at);
    }
    commands.entity(entity).insert(Dirty::<FoldState>::new());
    commands.trigger(ViewportRenderRequest::new(entity));
    commands.trigger(CursorRenderRequest::from(entity));
}

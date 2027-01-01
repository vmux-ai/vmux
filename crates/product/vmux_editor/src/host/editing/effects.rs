use super::document::{Edited, PasteTextRequest};
use super::*;
use crate::edit::command::ScrollPlacement;
use crate::edit::document::Revision;
use crate::host::edit::buffer::LineStart;
use crate::host::edit::core::{CaretCursorPos, CaretSet, DocumentSaved, PrimarySelection};
use crate::host::editor::FileView;
use crate::host::fold::{
    FoldClosed, FoldOpened, FoldRecursiveToggled, FoldState, FoldToggled, HidingFoldHeader,
};
use crate::host::language::LspChangeElapsed;
use crate::host::navigation::{CheckoutPreview, CheckoutTab, ReadOnlyPreview};
use crate::host::viewport::{ScrolledCursorMoved, ViewportScrollDelta};
use crate::host::wrap::{WrapPosition, WrapView};
use crate::lsp::manager::LintRan;
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::{Commands, Entity, EntityEvent, Has, NonSend, On, Query, With};
use vmux_cef::prelude::{Browsers, can_emit_to};
use vmux_contract::event::{FileEncoding, FileEncodingEvent};
use vmux_contract::layout::tab::TabHierarchy;
use vmux_ecs::Dirty;
use vmux_ecs::clipboard::Clipboard;
use vmux_ecs::watch::SuppressWatchPath;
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
    pub(crate) encoding: Option<FileEncoding>,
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
    pub(super) placement: ScrollPlacement,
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
    let bytes = match Vec::try_from(crate::encoding::Reencode {
        encoding,
        text: &body,
    }) {
        Ok(bytes) => bytes,
        Err(unmappable) => {
            tracing::warn!(path = %path.display(), "editor save refused: {unmappable}");
            if browsers
                .as_deref()
                .is_some_and(|browsers| can_emit_to(browsers, &entity))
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
    match vmux_path::AtomicPublication::from((path.as_ref(), bytes.as_ref())).result {
        Ok(()) => {
            commands.trigger(SuppressWatchPath {
                author: Some(entity),
                ..SuppressWatchPath::from(&path)
            });
            let encoding_changed = edit.core.buffer.encoding != encoding;
            edit.core.buffer.encoding = encoding;
            let was_dirty = edit.core.revision.dirty;
            let _ = DocumentSaved::from(&mut edit.core);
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
                    .is_some_and(|browsers| can_emit_to(browsers, &entity))
            {
                commands.trigger(vmux_contract::FileUiStateWrite::from_event(
                    entity,
                    &FileEncodingEvent { encoding },
                ));
            }
            commands
                .entity(entity)
                .insert(Dirty::<LspChangeElapsed>::default())
                .remove::<LintRan>();
        }
        Err(e) => {
            tracing::warn!(path = %path.display(), "editor save failed: {e}");
            if browsers
                .as_deref()
                .is_some_and(|browsers| can_emit_to(browsers, &entity))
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
    documents: Query<&Revision>,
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
    let Some(text) = Clipboard::read_text() else {
        return;
    };
    commands.trigger(PasteTextRequest {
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
    let visible = <&WrapView>::from((&mut edit, &*vp)).total_rows;
    let target = (vp.top_row as i64 + event.lines as i64).clamp(0, u32::MAX as i64) as u32;
    let target = <(u32, u32)>::from(ScrollWindow {
        total_lines: visible,
        top_line: target,
        rows: vp.rows as u32,
    })
    .0;
    if let Some(scroll) = ViewportScrollDelta::from((&mut *vp, target)).0
        && browsers
            .as_deref()
            .is_some_and(|browsers| can_emit_to(browsers, &entity))
    {
        commands.trigger(vmux_contract::FileUiStateWrite::from_event(entity, &scroll));
    }
    edit.core.viewport.top_row = vp.top_row;
    if ScrolledCursorMoved::from((&*vp, &mut edit)).0 {
        commands.trigger(CursorRenderRequest::from(entity));
    }
    commands.trigger(ViewportRenderRequest::from(entity));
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
    let cursor = CaretCursorPos::from((
        &*edit.core.buffer,
        PrimarySelection::from(&*edit.core.carets).0,
    ))
    .0;
    let row = WrapPosition::from((
        <&WrapView>::from((&mut edit, &*vp)),
        cursor.line,
        cursor.col,
    ))
    .0;
    let rows = vp.rows.max(1) as u32;
    let target = match event.placement {
        ScrollPlacement::Top => row,
        ScrollPlacement::Center => row.saturating_sub(rows / 2),
        ScrollPlacement::Bottom => row.saturating_sub(rows - 1),
    };
    if let Some(scroll) = ViewportScrollDelta::from((&mut *vp, target)).0
        && browsers
            .as_deref()
            .is_some_and(|browsers| can_emit_to(browsers, &entity))
    {
        commands.trigger(vmux_contract::FileUiStateWrite::from_event(entity, &scroll));
    }
    edit.core.viewport.top_row = vp.top_row;
    commands.trigger(ViewportRenderRequest::from(entity));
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
    let line = CaretCursorPos::from((
        &*edit.core.buffer,
        PrimarySelection::from(&*edit.core.carets).0,
    ))
    .0
    .line;
    let _ = FoldToggled::from((&mut *edit.folds, line));
    let () = From::from(&mut edit);
    if let Some(header) = HidingFoldHeader::from((&*edit.folds, line)).0 {
        let at = LineStart::from((&edit.core.buffer, header as usize)).0;
        let _ = CaretSet::from((&mut edit.core, at));
    }
    commands
        .entity(entity)
        .insert(Dirty::<FoldState>::default());
    commands.trigger(ViewportRenderRequest::from(entity));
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
    let line = CaretCursorPos::from((
        &*edit.core.buffer,
        PrimarySelection::from(&*edit.core.carets).0,
    ))
    .0
    .line;
    let _ = FoldOpened::from((&mut *edit.folds, line));
    let () = From::from(&mut edit);
    if let Some(header) = HidingFoldHeader::from((&*edit.folds, line)).0 {
        let at = LineStart::from((&edit.core.buffer, header as usize)).0;
        let _ = CaretSet::from((&mut edit.core, at));
    }
    commands
        .entity(entity)
        .insert(Dirty::<FoldState>::default());
    commands.trigger(ViewportRenderRequest::from(entity));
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
    let line = CaretCursorPos::from((
        &*edit.core.buffer,
        PrimarySelection::from(&*edit.core.carets).0,
    ))
    .0
    .line;
    let _ = FoldClosed::from((&mut *edit.folds, line));
    let () = From::from(&mut edit);
    if let Some(header) = HidingFoldHeader::from((&*edit.folds, line)).0 {
        let at = LineStart::from((&edit.core.buffer, header as usize)).0;
        let _ = CaretSet::from((&mut edit.core, at));
    }
    commands
        .entity(entity)
        .insert(Dirty::<FoldState>::default());
    commands.trigger(ViewportRenderRequest::from(entity));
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
    let line = CaretCursorPos::from((
        &*edit.core.buffer,
        PrimarySelection::from(&*edit.core.carets).0,
    ))
    .0
    .line;
    let _ = FoldRecursiveToggled::from((&mut *edit.folds, line));
    let () = From::from(&mut edit);
    if let Some(header) = HidingFoldHeader::from((&*edit.folds, line)).0 {
        let at = LineStart::from((&edit.core.buffer, header as usize)).0;
        let _ = CaretSet::from((&mut edit.core, at));
    }
    commands
        .entity(entity)
        .insert(Dirty::<FoldState>::default());
    commands.trigger(ViewportRenderRequest::from(entity));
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
    let line = CaretCursorPos::from((
        &*edit.core.buffer,
        PrimarySelection::from(&*edit.core.carets).0,
    ))
    .0
    .line;
    edit.folds.collapsed = edit.folds.regions.iter().map(|r| r.start).collect();
    let () = From::from(&mut edit);
    if let Some(header) = HidingFoldHeader::from((&*edit.folds, line)).0 {
        let at = LineStart::from((&edit.core.buffer, header as usize)).0;
        let _ = CaretSet::from((&mut edit.core, at));
    }
    commands
        .entity(entity)
        .insert(Dirty::<FoldState>::default());
    commands.trigger(ViewportRenderRequest::from(entity));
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
    let line = CaretCursorPos::from((
        &*edit.core.buffer,
        PrimarySelection::from(&*edit.core.carets).0,
    ))
    .0
    .line;
    edit.folds.collapsed.clear();
    let () = From::from(&mut edit);
    if let Some(header) = HidingFoldHeader::from((&*edit.folds, line)).0 {
        let at = LineStart::from((&edit.core.buffer, header as usize)).0;
        let _ = CaretSet::from((&mut edit.core, at));
    }
    commands
        .entity(entity)
        .insert(Dirty::<FoldState>::default());
    commands.trigger(ViewportRenderRequest::from(entity));
    commands.trigger(CursorRenderRequest::from(entity));
}

use super::document::Edited;
use super::*;
use crate::host::edit::buffer::BufferCoords;
use crate::host::edit::highlight_cache::HighlightInvalidated;
use crate::host::editor::FileView;
use crate::host::fold::{FoldIndent, FoldRegionsUpdated, FoldRevealed, FoldView};
use crate::host::viewport::{AutoscrollTarget, ViewportScrollDelta};
use crate::rope::LineCount;
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::{Commands, NonSend, On, Query, With};
use vmux_cef::prelude::Browsers;
use vmux_contract::FileUiStateWrite;
use vmux_ecs::scroll::{EDITOR_OVERSCAN_K, OVERSCAN_CAP, OVERSCAN_FLOOR, Overscan};

pub(super) struct ProjectionPlugin;

impl Plugin for ProjectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(project);
    }
}

fn project(
    trigger: On<Edited>,
    mut views: Query<(Edit, &mut FileViewport, &mut vmux_git::GitDiffSource), With<FileView>>,
    clipboard: Query<&ClipboardHandle>,
    browsers: Option<NonSend<Browsers>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let entity = event.entity;
    let Ok((mut edit, mut vp, mut diff_source)) = views.get_mut(entity) else {
        return;
    };
    if event.document != edit.core.revision.identity {
        return;
    }
    let (text_changed, cursor_stale, dirty_changed) = (
        event.outcome.text_changed,
        event.cursor_changed,
        event.outcome.dirty_changed,
    );
    let mut fold_changed = false;
    let top_before = vp.top_row;
    if text_changed {
        let line = BufferCoords::from((&edit.core.buffer, edit.core.primary().head)).0;
        let _ = HighlightInvalidated::from((&mut *edit.hl, line.saturating_sub(1)));
    }
    if let Some(value) = event.outcome.yank.as_ref()
        && clipboard
            .iter()
            .next()
            .is_some_and(|h| h.0 && vmux_ecs::clipboard::Clipboard::write_blocking(&value.text))
    {
        edit.core.registers.clipboard_shadow.clone_from(&value.text);
    }
    if text_changed {
        let regions = FoldIndent(&edit.core.buffer.rope).regions();
        let _ = FoldRegionsUpdated::from((&mut *edit.folds, regions));
        edit.sync_fold_view();
    }
    {
        let total = LineCount::from(&edit.core.buffer.rope).0 as u32;
        let caret_line = edit.core.cursor_pos().line;
        if FoldView::from((&*edit.folds, total)).is_hidden(caret_line) {
            let _ = FoldRevealed::from((&mut *edit.folds, caret_line));
            edit.sync_fold_view();
            fold_changed = true;
        }
    }
    if let Some(top) = AutoscrollTarget::from((&*vp, &mut edit)).0 {
        if let Some(scroll) = ViewportScrollDelta::from((&mut *vp, top)).0
            && browsers.as_deref().is_some_and(|b| b.can_emit_to(&entity))
        {
            commands.trigger(FileUiStateWrite::from_event(entity, &scroll));
        }
        edit.core.viewport.top_row = vp.top_row;
    }
    let overscan = Overscan::new(vp.rows, EDITOR_OVERSCAN_K, OVERSCAN_FLOOR, OVERSCAN_CAP).rows();
    if text_changed || fold_changed || vp.top_row.abs_diff(top_before) > overscan / 2 {
        commands.trigger(ViewportRenderRequest::new(entity));
    }
    if text_changed || cursor_stale || fold_changed {
        commands.trigger(CursorRenderRequest::new(entity));
        if ParsedNote::supports(&edit.core.buffer.path) {
            commands.entity(entity).remove::<NoteSent>();
        }
    }
    if fold_changed {
        commands.entity(entity).insert(FoldsDirty);
    }
    if dirty_changed {
        commands.entity(entity).insert(OpenEditorsDirty);
    }
    if text_changed || dirty_changed {
        diff_source.content = edit.core.buffer.rope.to_string();
        diff_source.dirty = edit.core.revision.dirty;
        let dirty = FileDirtyEvent {
            dirty: edit.core.revision.dirty,
        };
        commands.trigger(FileUiStateWrite::from_event(entity, &dirty));
    }
    if text_changed {
        edit.refresh_parsed_note();
        let markdown = edit.is_note();
        let mut entity_commands = commands.entity(entity);
        entity_commands
            .insert(LspEditDirty)
            .remove::<crate::lsp::manager::LintRan>();
        if markdown {
            entity_commands.remove::<NoteSent>().insert(OutlineDirty);
        }
    }
}

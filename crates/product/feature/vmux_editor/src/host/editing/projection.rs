use super::document::Edited;
use super::*;
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::{Commands, On, Query};

pub(super) struct ProjectionPlugin;

impl Plugin for ProjectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(project);
    }
}

fn project(
    trigger: On<Edited>,
    mut views: Query<(Edit, &mut FileViewport, &mut vmux_git::GitDiffSource)>,
    mut clipboard: crate::host::delivery::Clipboard,
    browsers: crate::host::delivery::Surface,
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
    let text_changed = event.outcome.text_changed;
    let cursor_stale = event.cursor_changed;
    let dirty_changed = event.outcome.dirty_changed;
    let mut fold_changed = false;
    let top_before = vp.top_row;
    if text_changed {
        let line = {
            let crate::host::edit::buffer::BufferCoords(line, col) =
                crate::host::edit::buffer::BufferCoords::from((
                    &edit.core.buffer,
                    edit.core.primary().head,
                ));
            (line, col)
        }
        .0;
        let _ = crate::host::edit::highlight_cache::HighlightInvalidated::from((
            &mut *edit.hl,
            line.saturating_sub(1),
        ));
    }
    if let Some(value) = event.outcome.yank.as_ref()
        && clipboard.write(entity, value.text.clone())
    {
        edit.core.registers.clipboard_shadow.clone_from(&value.text);
    }
    if text_changed {
        let regions = crate::host::fold::FoldIndent(&edit.core.buffer.rope).regions();
        let _ = crate::host::fold::FoldRegionsUpdated::from((&mut *edit.folds, regions));
        edit.sync_fold_view();
    }
    {
        let total = edit.core.buffer.rope.len_lines().max(1) as u32;
        let caret_line = edit.core.cursor_pos().line;
        if crate::host::fold::FoldView::from((&*edit.folds, total)).is_hidden(caret_line) {
            let _ = crate::host::fold::FoldRevealed::from((&mut *edit.folds, caret_line));
            edit.sync_fold_view();
            fold_changed = true;
        }
    }
    if let Some(top) = crate::host::viewport::AutoscrollTarget::from((&*vp, &mut edit)).0 {
        if let Some(scroll) = crate::host::viewport::ViewportScrollDelta::from((&mut *vp, top)).0
            && browsers.can_emit_to(&entity)
        {
            commands.trigger(vmux_ecs::FileUiStateWrite::from_event(entity, &scroll));
        }
        edit.core.viewport.top_row = vp.top_row;
    }
    let overscan = vmux_ecs::scroll::Overscan::new(
        vp.rows,
        vmux_ecs::scroll::EDITOR_OVERSCAN_K,
        vmux_ecs::scroll::OVERSCAN_FLOOR,
        vmux_ecs::scroll::OVERSCAN_CAP,
    )
    .rows();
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
        commands.trigger(vmux_ecs::FileUiStateWrite::from_event(
            entity,
            &FileDirtyEvent {
                dirty: edit.core.revision.dirty,
            },
        ));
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

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_cef::prelude::Browsers;
use vmux_contract::FileUiStateWrite;
use vmux_contract::event::FileDirtyEvent;
use vmux_ecs::Dirty;
use vmux_ecs::clipboard::Clipboard;
use vmux_ecs::scroll::{EDITOR_OVERSCAN_K, OVERSCAN_CAP, OVERSCAN_FLOOR, Overscan};
use vmux_git::DiffSource;
use vmux_markdown::Parser as MarkdownParser;

use super::document::Edited;
use super::{document, effects, input};
use crate::host::edit::buffer::BufferCoords;
use crate::host::edit::core::{CaretCursorPos, PrimarySelection};
use crate::host::edit::highlight_cache::HighlightInvalidated;
use crate::host::editor::{Edit, FileView};
use crate::host::explorer::{ExplorerState, OutlineRows};
use crate::host::fold::{
    FoldIndent, FoldRegionsUpdated, FoldRevealed, FoldState, FoldView, LineHidden,
};
use crate::host::language::LspChangeElapsed;
use crate::host::markdown::ParsedNote;
use crate::host::note::NoteSent;
use crate::host::viewport::{
    AutoscrollTarget, CursorRenderRequest, FileViewport, ViewportRenderRequest, ViewportScrollDelta,
};
use crate::lsp::manager::LintRan;
use crate::rope::LineCount;

#[derive(Component)]
pub(in crate::host) struct ClipboardHandle(pub(crate) bool);

impl Default for ClipboardHandle {
    fn default() -> Self {
        Self(true)
    }
}

pub(in crate::host) struct EditExecutionPlugin;

impl Plugin for EditExecutionPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            document::DocumentPlugin,
            input::InputPlugin,
            effects::EffectsPlugin,
        ))
        .add_observer(project);
        let world = app.world_mut();
        if world
            .query::<&ClipboardHandle>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((Name::new("Editor clipboard"), ClipboardHandle::default()));
        }
    }
}

fn project(
    trigger: On<Edited>,
    mut views: Query<(Edit, &mut FileViewport, &mut DiffSource), With<FileView>>,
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
        let line = BufferCoords::from((
            &edit.core.buffer,
            PrimarySelection::from(&*edit.core.carets).0.head,
        ))
        .0;
        let _ = HighlightInvalidated::from((&mut *edit.hl, line.saturating_sub(1)));
    }
    if let Some(value) = event.outcome.yank.as_ref()
        && clipboard
            .iter()
            .next()
            .is_some_and(|h| h.0 && Clipboard::write_blocking(&value.text))
    {
        edit.core.registers.clipboard_shadow.clone_from(&value.text);
    }
    if text_changed {
        let regions = Vec::from(FoldIndent(&edit.core.buffer.rope));
        let _ = FoldRegionsUpdated::from((&mut *edit.folds, regions));
        let () = From::from(&mut edit);
    }
    {
        let total = LineCount::from(&edit.core.buffer.rope).0 as u32;
        let caret_line = CaretCursorPos::from((
            &*edit.core.buffer,
            PrimarySelection::from(&*edit.core.carets).0,
        ))
        .0
        .line;
        if LineHidden::from((&FoldView::from((&*edit.folds, total)), caret_line)).0 {
            let _ = FoldRevealed::from((&mut *edit.folds, caret_line));
            let () = From::from(&mut edit);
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
        commands.trigger(ViewportRenderRequest::from(entity));
    }
    if text_changed || cursor_stale || fold_changed {
        commands.trigger(CursorRenderRequest::from(entity));
        if MarkdownParser::supports_path(&edit.core.buffer.path) {
            commands.entity(entity).remove::<NoteSent>();
        }
    }
    if fold_changed {
        commands.entity(entity).insert(Dirty::<FoldState>::new());
    }
    if dirty_changed {
        commands
            .entity(entity)
            .insert(Dirty::<ExplorerState>::new());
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
        edit.cache.parsed_note = MarkdownParser::supports_path(&edit.core.buffer.path)
            .then(|| ParsedNote::from((edit.core.buffer.rope.to_string().as_str(), edit.hl.dark)));
        let markdown = edit.cache.parsed_note.is_some();
        let mut entity_commands = commands.entity(entity);
        entity_commands
            .insert(Dirty::<LspChangeElapsed>::new())
            .remove::<LintRan>();
        if markdown {
            entity_commands
                .remove::<NoteSent>()
                .insert(Dirty::<OutlineRows>::new());
        }
    }
}

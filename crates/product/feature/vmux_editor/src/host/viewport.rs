use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_cef::prelude::Browsers;
use vmux_contract::FileUiStateWrite;
use vmux_contract::event::{
    FileCursorEvent, FileFoldToggle, FileResizeEvent, FileScrollByEvent, FileScrollEvent,
    FileViewportPatch,
};
use vmux_ecs::scroll::{
    EDITOR_OVERSCAN_K, OVERSCAN_CAP, OVERSCAN_FLOOR, Overscan, ScrollWindow, ViewportRows,
};
use vmux_ecs::{Dirty, UiEvent, UiIpcEventPlugin};
use vmux_path::PathIdentity;

use crate::host::edit::Selection;
use crate::host::edit::buffer::{BufferCoords, BufferOffset, LineStart};
use crate::host::edit::highlight_cache::{HighlightSchemeUpdated, HighlightedLines};
use crate::host::editing::document::CaretsCollapsed;
use crate::host::editor::{Edit, EditItem, FileView};
use crate::host::file_lifecycle::EditorFileLoadedSet;
use crate::host::fold::{
    FoldHeaderToggled, FoldIndent, FoldRegionsUpdated, FoldState, FoldView, HidingFoldHeader,
    LineFoldGutter, StickyFoldHeaders,
};
use crate::host::highlight::HighlightScheme;
use crate::host::keymap::EditorKeymap;
use crate::keymap::KeymapKind;
use crate::rope::LineCount;

pub(crate) struct ViewportPlugin;

impl Plugin for ViewportPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiIpcEventPlugin::<(
            FileResizeEvent,
            FileScrollEvent,
            FileFoldToggle,
        )>::default())
            .add_systems(
                Update,
                (
                    sync_wrap_settings.after(EditorFileLoadedSet),
                    rehighlight_on_color_scheme,
                    apply_lsp_folds.before(crate::host::fold_preferences::FoldSet::Project),
                ),
            )
            .add_observer(file_resize)
            .add_observer(file_scroll)
            .add_observer(file_fold_toggle)
            .add_observer(render)
            .add_observer(render_cursor);
        let world = app.world_mut();
        let mut schemes = world.query::<&HighlightScheme>();
        if schemes.iter(world).next().is_none() {
            let scheme = HighlightScheme::default();
            world.spawn((Name::new("Editor highlight scheme"), scheme));
        }
    }
}

#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct FileViewport {
    pub(crate) top_row: u32,
    pub(crate) rows: u16,
    pub(crate) wrap_columns: u16,
    pub(crate) word_wrap: vmux_api::editor::WordWrap,
    pub(crate) word_wrap_column: u16,
    pub(crate) scroll_revision: u64,
}

#[derive(Clone, Copy)]
pub(crate) struct ViewportScrollDelta(pub(crate) Option<FileScrollByEvent>);

impl From<(&mut FileViewport, u32)> for ViewportScrollDelta {
    fn from((viewport, top): (&mut FileViewport, u32)) -> Self {
        let previous = viewport.top_row;
        if top == previous {
            return Self(None);
        }
        viewport.top_row = top;
        viewport.scroll_revision = viewport.scroll_revision.wrapping_add(1).max(1);
        Self(Some(FileScrollByEvent {
            revision: viewport.scroll_revision,
            lines: top as i32 - previous as i32,
        }))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct AutoscrollTarget(pub(crate) Option<u32>);

impl From<(&FileViewport, &mut EditItem<'_, '_>)> for AutoscrollTarget {
    fn from((viewport, edit): (&FileViewport, &mut EditItem<'_, '_>)) -> Self {
        if viewport.rows == 0 {
            return Self(None);
        }
        let cursor = edit.core.cursor_pos();
        let row = edit
            .wrapped_view(viewport)
            .position(cursor.line, cursor.col)
            .0;
        if row < viewport.top_row {
            return Self(Some(row));
        }
        if row >= viewport.top_row + viewport.rows as u32 {
            return Self(Some(row + 1 - viewport.rows as u32));
        }
        Self(None)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ScrolledCursorMoved(pub(crate) bool);

impl From<(&FileViewport, &mut EditItem<'_, '_>)> for ScrolledCursorMoved {
    fn from((viewport, edit): (&FileViewport, &mut EditItem<'_, '_>)) -> Self {
        if viewport.rows == 0 {
            return Self(false);
        }
        let cursor = edit.core.cursor_pos();
        let top = viewport.top_row;
        let bottom = top + viewport.rows as u32 - 1;
        let row = edit
            .wrapped_view(viewport)
            .position(cursor.line, cursor.col)
            .0;
        let wanted = if row < top {
            top
        } else if row > bottom {
            bottom
        } else {
            return Self(false);
        };
        let Some(line) = edit.wrapped_view(viewport).line_at(wanted) else {
            return Self(false);
        };
        if line == cursor.line {
            return Self(false);
        }
        let col = edit.core.char_at_cell(line as usize, cursor.col);
        let at = BufferOffset::from((&edit.core.buffer, BufferCoords(line as usize, col))).0;
        if edit.core.mode.value.is_visual() {
            let anchor = edit.core.primary().anchor;
            edit.core.carets.selections = vec![Selection { anchor, head: at }];
            return Self(true);
        }
        let _ = CaretsCollapsed::from(&mut edit.core);
        edit.core.set_caret(at);
        Self(true)
    }
}

const STICKY_SCROLL_DEPTH: usize = 5;

pub(crate) struct ViewportPatch(pub(crate) FileViewportPatch);

impl From<(&FileViewport, &mut EditItem<'_, '_>)> for ViewportPatch {
    fn from((viewport, edit): (&FileViewport, &mut EditItem<'_, '_>)) -> Self {
        let total = LineCount::from(&edit.core.buffer.rope).0 as u32;
        let wrap = edit.wrapped_view(viewport);
        let (visible, wrap_columns) = (wrap.total_rows(), wrap.columns());
        let (visible_first, visible_end) =
            ScrollWindow::new(visible, viewport.top_row, viewport.rows).range();
        let overscan = Overscan::new(
            viewport.rows,
            EDITOR_OVERSCAN_K,
            OVERSCAN_FLOOR,
            OVERSCAN_CAP,
        )
        .rows();
        let first_row = visible_first.saturating_sub(overscan);
        let end_row = (visible_end + overscan).min(visible);
        let visible_top = wrap.line_at(visible_first);
        let layouts = wrap.window(first_row, end_row);
        let first_row = layouts.first().map_or(first_row, |line| line.row);
        let mut lines = Vec::with_capacity(layouts.len());
        if let (Some(first_line), Some(last_line)) = (
            layouts.first().map(|layout| layout.line_no),
            layouts.last().map(|layout| layout.line_no),
        ) {
            let mut window = HighlightedLines::from((
                &mut *edit.hl,
                &edit.core.buffer.rope,
                first_line as usize,
                last_line as usize + 1,
            ))
            .0;
            let indent_width = edit.indent_width();
            for layout in &layouts {
                let Some(line) = window.get_mut((layout.line_no - first_line) as usize) else {
                    continue;
                };
                let mut line = std::mem::take(line);
                line.fold = LineFoldGutter::from((&*edit.folds, layout.line_no)).0;
                line.indent_levels = FoldIndent(&edit.core.buffer.rope)
                    .levels(indent_width, layout.line_no as usize);
                lines.push(line);
            }
        }
        let mut sticky = Vec::new();
        if let Some(top) = visible_top {
            let indent_width = edit.indent_width();
            for header in StickyFoldHeaders::from((&*edit.folds, top, STICKY_SCROLL_DEPTH)).0 {
                let at = header as usize;
                let mut window =
                    HighlightedLines::from((&mut *edit.hl, &edit.core.buffer.rope, at, at + 1)).0;
                if let Some(mut line) = window.drain(..).next() {
                    line.fold = LineFoldGutter::from((&*edit.folds, header)).0;
                    line.indent_levels =
                        FoldIndent(&edit.core.buffer.rope).levels(indent_width, at);
                    sticky.push(line);
                }
            }
        }
        Self(FileViewportPatch {
            first_row,
            total_rows: visible,
            total_lines: total,
            wrap_columns,
            layouts,
            lines,
            sticky,
        })
    }
}

#[derive(EntityEvent)]
pub(crate) struct ViewportRenderRequest {
    #[event_target]
    entity: Entity,
}

impl ViewportRenderRequest {
    pub(crate) fn new(entity: Entity) -> Self {
        Self { entity }
    }
}

fn render(
    trigger: On<ViewportRenderRequest>,
    mut views: Query<(Edit, &FileViewport), With<FileView>>,
    browsers: Option<NonSend<Browsers>>,
    mut commands: Commands,
) {
    let entity = trigger.entity;
    if !browsers.as_deref().is_some_and(|b| b.can_emit_to(&entity)) {
        return;
    }
    let Ok((mut edit, viewport)) = views.get_mut(entity) else {
        return;
    };
    commands.trigger(FileUiStateWrite::from_event(
        entity,
        &ViewportPatch::from((viewport, &mut edit)).0,
    ));
}

#[derive(EntityEvent)]
pub(crate) struct CursorRenderRequest {
    #[event_target]
    entity: Entity,
}

impl From<Entity> for CursorRenderRequest {
    fn from(entity: Entity) -> Self {
        Self { entity }
    }
}

fn render_cursor(
    trigger: On<CursorRenderRequest>,
    mut views: Query<
        (Edit, &EditorKeymap, &FileViewport),
        (With<crate::keymap::vim::VimKeymap>, With<FileView>),
    >,
    browsers: Option<NonSend<Browsers>>,
    mut commands: Commands,
) {
    let entity = trigger.entity;
    if !browsers.as_deref().is_some_and(|b| b.can_emit_to(&entity)) {
        return;
    }
    let Ok((mut edit, keymap, viewport)) = views.get_mut(entity) else {
        return;
    };
    let total = LineCount::from(&edit.core.buffer.rope).0 as u32;
    let view = FoldView::from((&*edit.folds, total));
    let source_primary = edit.core.cursor_pos();
    let mut primary = source_primary;
    let (span_first, span_rows) = {
        let wrap = edit.wrapped_view(viewport);
        let visible = wrap.total_rows();
        let (first_row, end_row) =
            ScrollWindow::new(visible, viewport.top_row, viewport.rows).range();
        let overscan = Overscan::new(
            viewport.rows,
            EDITOR_OVERSCAN_K,
            OVERSCAN_FLOOR,
            OVERSCAN_CAP,
        )
        .rows();
        let from = first_row.saturating_sub(overscan);
        let to = end_row.saturating_add(overscan).min(visible);
        let first_line = wrap.line_at(from).unwrap_or(0);
        let last_line = wrap.line_at(to.saturating_sub(1)).unwrap_or(first_line);
        let rows = last_line.saturating_sub(first_line).saturating_add(1);
        (first_line, rows.min(u16::MAX as u32) as u16)
    };
    let mut raw_selections = edit.core.sel_spans(span_first, span_rows);
    raw_selections.retain(|s| !view.is_hidden(s.line));
    let mut raw_word_highlights = edit.core.word_highlight_spans(span_first, span_rows);
    raw_word_highlights.retain(|s| !view.is_hidden(s.line));
    edit.core.refresh_search_matches();
    let matches = edit.core.cached_search_matches();
    let mut raw_search = edit.core.search_spans(matches, span_first, span_rows);
    raw_search.retain(|s| !view.is_hidden(s.line));
    let caret = edit.core.primary().head;
    let search_index = matches
        .iter()
        .position(|f| f.contains(&caret) || f.start == caret)
        .map_or(0, |at| at as u32 + 1);
    let search_total = matches.len() as u32;
    let mut carets = edit.core.cursor_positions();
    carets.retain(|c| !view.is_hidden(c.line));
    let wrap = edit.wrapped_view(viewport);
    (primary.row, primary.col) = wrap.position(primary.line, primary.col);
    for caret in &mut carets {
        (caret.row, caret.col) = wrap.position(caret.line, caret.col);
    }
    let selections = wrap.selections(raw_selections.iter().copied());
    let search = wrap.selections(raw_search.iter().copied());
    let word_highlights = wrap.selections(raw_word_highlights.iter().copied());
    commands.trigger(FileUiStateWrite::from_event(
        entity,
        &FileCursorEvent {
            search_total,
            search_index,
            mode: edit.core.mode.value,
            mode_label: match keymap.0 {
                KeymapKind::Vim => edit.core.mode.value.label().to_string(),
                KeymapKind::Vscode => String::new(),
            },
            primary,
            carets,
            selections,
            source_primary,
            source_selections: raw_selections,
            search,
            word_highlights,
        },
    ));
    if edit.is_note() {
        commands.trigger(super::note::RenderRequest::from(entity));
    }
}

fn rehighlight_on_color_scheme(
    mut changes: PopulatedMessageReader<vmux_contract::ColorSchemeChanged>,
    mut schemes: Query<&mut HighlightScheme>,
    mut views: Query<(Entity, Edit), With<FileViewport>>,
    mut commands: Commands,
) {
    let Some(change) = changes.read().last().copied() else {
        return;
    };
    let dark = matches!(change.0, vmux_contract::ResolvedScheme::Dark);
    if let Ok(mut scheme) = schemes.single_mut() {
        scheme.dark = dark;
    }
    for (entity, mut edit) in &mut views {
        let _ = HighlightSchemeUpdated::from((&mut *edit.hl, dark));
        if edit.is_note() {
            edit.refresh_parsed_note();
            commands.trigger(super::note::RenderRequest::from(entity));
        }
        commands.trigger(ViewportRenderRequest::new(entity));
    }
}

fn sync_wrap_settings(
    If(settings): If<Single<&crate::EditorSettings>>,
    mut views: Populated<(
        Entity,
        &mut FileViewport,
        Option<Edit>,
        Has<EditorKeymap>,
        Has<FileView>,
    )>,
    browsers: Option<NonSend<Browsers>>,
    mut commands: Commands,
) {
    for (entity, mut viewport, edit, has_keymap, has_file_view) in &mut views {
        let wanted_column = settings.word_wrap_column.max(1);
        if viewport.word_wrap == settings.word_wrap && viewport.word_wrap_column == wanted_column {
            continue;
        }
        let showing = viewport.top_row;
        viewport.word_wrap = settings.word_wrap;
        viewport.word_wrap_column = wanted_column;
        viewport.top_row = 0;
        if let Some(mut edit) = edit {
            let wanted = AutoscrollTarget::from((&*viewport, &mut edit)).0;
            viewport.top_row = showing;
            if viewport.rows > 0 {
                if let Some(scroll) =
                    ViewportScrollDelta::from((&mut *viewport, wanted.unwrap_or(0))).0
                    && has_file_view
                    && browsers.as_deref().is_some_and(|b| b.can_emit_to(&entity))
                {
                    commands.trigger(FileUiStateWrite::from_event(entity, &scroll));
                }
                edit.core.viewport.top_row = viewport.top_row;
            }
            commands.trigger(ViewportRenderRequest::new(entity));
            if has_keymap {
                commands.trigger(CursorRenderRequest::from(entity));
            }
        }
    }
}

fn file_resize(
    trigger: On<UiEvent<FileResizeEvent>>,
    mut views: Query<(&mut FileViewport, Option<Edit>, Has<EditorKeymap>)>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let event = &trigger.event().payload;
    let Ok((mut viewport, edit, has_keymap)) = views.get_mut(entity) else {
        return;
    };
    let rows = ViewportRows::from_pixels(event.char_height, event.viewport_height).get();
    if viewport.rows == rows && viewport.wrap_columns == event.wrap_columns {
        return;
    }
    viewport.rows = rows;
    viewport.wrap_columns = event.wrap_columns;
    if let Some(mut edit) = edit {
        edit.core.viewport.rows = viewport.rows;
        edit.core.viewport.top_row = viewport.top_row;
        commands.trigger(ViewportRenderRequest::new(entity));
        if has_keymap {
            commands.trigger(CursorRenderRequest::from(entity));
        }
    }
}

fn file_scroll(
    trigger: On<UiEvent<FileScrollEvent>>,
    mut views: Query<(Edit, &mut FileViewport), With<EditorKeymap>>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let event = &trigger.event().payload;
    let Ok((mut edit, mut viewport)) = views.get_mut(entity) else {
        return;
    };
    let visible = edit.wrapped_view(&viewport).total_rows();
    viewport.top_row = ScrollWindow::new(visible, event.top_row, viewport.rows).top();
    edit.core.viewport.top_row = viewport.top_row;
    if !event.needs_rows {
        return;
    }
    commands.trigger(ViewportRenderRequest::new(entity));
    commands.trigger(CursorRenderRequest::from(entity));
}

fn file_fold_toggle(
    trigger: On<UiEvent<FileFoldToggle>>,
    mut views: Query<Edit, (With<EditorKeymap>, With<FileViewport>)>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let line = trigger.event().payload.line;
    let Ok(mut edit) = views.get_mut(entity) else {
        return;
    };
    let caret_line = edit.core.cursor_pos().line;
    let _ = FoldHeaderToggled::from((&mut *edit.folds, line));
    edit.sync_fold_view();
    if let Some(header) = HidingFoldHeader::from((&*edit.folds, caret_line)).0 {
        let at = LineStart::from((&edit.core.buffer, header as usize)).0;
        edit.core.set_caret(at);
    }
    commands.trigger(ViewportRenderRequest::new(entity));
    commands.trigger(CursorRenderRequest::from(entity));
    commands.entity(entity).insert(Dirty::<FoldState>::new());
}

fn apply_lsp_folds(
    mut folds: PopulatedMessageReader<crate::host::lsp::manager::LspFolds>,
    mut views: Query<(Edit, &FileView), (With<EditorKeymap>, With<FileViewport>)>,
    lookup: vmux_lsp::Lookup,
    mut commands: Commands,
) {
    for fold in folds.read() {
        let Ok((mut edit, file)) = views.get_mut(fold.entity) else {
            continue;
        };
        if fold.origin.is_some_and(|origin| {
            origin.owner != fold.entity
                || !crate::lsp::manager::OriginCurrent::from((
                    &origin,
                    file.path.as_path(),
                    edit.core.revision.content,
                    &lookup,
                ))
                .0
        }) {
            continue;
        }
        if PathIdentity::resolve(&file.path) != PathIdentity::resolve(&fold.path) {
            continue;
        }
        let regions = if fold.regions.is_empty() {
            FoldIndent(&edit.core.buffer.rope).regions()
        } else {
            fold.regions.clone()
        };
        let _ = FoldRegionsUpdated::from((&mut *edit.folds, regions));
        edit.sync_fold_view();
        commands.trigger(ViewportRenderRequest::new(fold.entity));
        commands.trigger(CursorRenderRequest::from(fold.entity));
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use crate::rope::Rope;

    use super::*;
    use crate::host::edit::EditCommand;
    use crate::host::edit::highlight_cache::HighlightCache;

    struct Fixture {
        world: World,
        entity: Entity,
    }

    impl Fixture {
        fn new(editor: crate::host::editor::EditorBundle, viewport: FileViewport) -> Self {
            let mut world = World::new();
            let entity = world.spawn((editor, viewport)).id();
            Self { world, entity }
        }

        fn at(cursor_line: usize, top_row: u32, rows: u16) -> Self {
            let text = (0..40).map(|i| format!("line {i}\n")).collect::<String>();
            let path = PathBuf::from("/tmp/scroll.rs");
            let mut core = crate::edit::Document::new(
                path.clone(),
                "Rust".into(),
                &text,
                crate::host::edit::EditMode::Normal,
            );
            core.carets = crate::host::edit::document::Carets::at(
                crate::host::edit::buffer::BufferOffset::from((
                    &core.buffer,
                    crate::host::edit::buffer::BufferCoords(cursor_line, 3),
                ))
                .0,
            );
            Self::new(
                crate::host::editor::EditorBundle::new(
                    core,
                    HighlightCache::new(&path),
                    crate::host::fold::FoldState::default(),
                ),
                FileViewport {
                    top_row,
                    rows,
                    wrap_columns: 0,
                    word_wrap: vmux_api::editor::WordWrap::Off,
                    word_wrap_column: 80,
                    scroll_revision: 0,
                },
            )
        }

        fn nested_file(lines: usize) -> Self {
            let mut text = String::new();
            for i in 0..lines {
                match i % 8 {
                    0 => text.push_str(&format!("fn f{i}() {{\n")),
                    7 => text.push_str("}\n"),
                    _ => text.push_str(&format!("    let v{i} = {i};\n")),
                }
            }
            let path = PathBuf::from("/tmp/window.rs");
            let core = crate::edit::Document::new(
                path.clone(),
                "Rust".into(),
                &text,
                crate::host::edit::EditMode::Normal,
            );
            let mut folds = crate::host::fold::FoldState::default();
            let _ = FoldRegionsUpdated::from((&mut folds, &core.buffer.rope));
            let mut fixture = Self::new(
                crate::host::editor::EditorBundle::new(core, HighlightCache::new(&path), folds),
                FileViewport {
                    top_row: 0,
                    rows: 40,
                    wrap_columns: 0,
                    word_wrap: vmux_api::editor::WordWrap::On,
                    word_wrap_column: 80,
                    scroll_revision: 0,
                },
            );
            fixture.edit().sync_fold_view();
            fixture
        }

        fn scrolling(top_row: u32, rows: u16) -> (App, Entity) {
            let text = (0..400).map(|i| format!("line {i}\n")).collect::<String>();
            let path = PathBuf::from("/tmp/scroll-report.rs");
            let core = crate::edit::Document::new(
                path.clone(),
                "Rust".into(),
                &text,
                crate::host::edit::EditMode::Normal,
            );
            let edit = crate::host::editor::EditorBundle::new(
                core,
                HighlightCache::new(&path),
                crate::host::fold::FoldState::default(),
            );
            let mut app = App::new();
            app.add_plugins((
                (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
                ViewportPlugin,
            ))
            .insert_non_send(Browsers::default());
            let entity = app
                .world_mut()
                .spawn((
                    edit,
                    FileViewport {
                        top_row,
                        rows,
                        wrap_columns: 0,
                        word_wrap: vmux_api::editor::WordWrap::Off,
                        word_wrap_column: 80,
                        scroll_revision: 0,
                    },
                    EditorKeymap(vmux_api::editor::KeymapKind::Vscode),
                ))
                .id();
            (app, entity)
        }

        fn edit(&mut self) -> EditItem<'_, 'static> {
            crate::host::editor::Edit::get_mut(&mut self.world, self.entity).unwrap()
        }

        fn viewport(&self) -> FileViewport {
            *self.world.get::<FileViewport>(self.entity).unwrap()
        }

        fn scrolled(&mut self, top_row: u32, wrap_columns: u16) {
            let mut viewport = self.world.get_mut::<FileViewport>(self.entity).unwrap();
            viewport.top_row = top_row;
            viewport.wrap_columns = wrap_columns;
        }

        fn follow_scrolled_cursor(&mut self) -> bool {
            let viewport = self.viewport();
            let mut edit = self.edit();
            ScrolledCursorMoved::from((&viewport, &mut edit)).0
        }

        fn cursor_line(&mut self) -> u32 {
            self.edit().core.cursor_pos().line
        }

        fn patch(&mut self) -> FileViewportPatch {
            let viewport = self.viewport();
            let mut edit = self.edit();
            ViewportPatch::from((&viewport, &mut edit)).0
        }

        fn paired(patch: &FileViewportPatch) -> bool {
            patch.lines.len() == patch.layouts.len()
                && std::iter::zip(&patch.lines, &patch.layouts)
                    .all(|(line, layout)| line.line_no == layout.line_no)
        }
    }

    #[test]
    fn collapsed_region_is_hidden_from_the_window() {
        let rope = Rope::from("fn a() {\n    x;\n    y;\n}\nz;\n");
        let mut folds = crate::host::fold::FoldState::default();
        let _ = FoldRegionsUpdated::from((&mut folds, &rope));
        let _ = crate::host::fold::FoldClosed::from((&mut folds, 0));
        let view = FoldView::from((&folds, LineCount::from(&rope).0 as u32));
        let visible = view.lines_for_window(0, view.visible_count());

        assert!(visible.contains(&0));
        assert!(!visible.contains(&1) && !visible.contains(&2));
        assert!(visible.contains(&3));
    }

    #[test]
    fn scrolling_past_the_caret_drags_it_to_the_top_edge() {
        let mut fixture = Fixture::at(2, 10, 20);
        assert!(fixture.follow_scrolled_cursor());
        assert_eq!(fixture.cursor_line(), 10);
    }

    #[test]
    fn scrolling_back_past_the_caret_drags_it_to_the_bottom_edge() {
        let mut fixture = Fixture::at(30, 0, 20);
        assert!(fixture.follow_scrolled_cursor());
        assert_eq!(fixture.cursor_line(), 19);
    }

    #[test]
    fn a_caret_still_on_screen_is_left_alone() {
        let mut fixture = Fixture::at(12, 10, 20);
        assert!(!fixture.follow_scrolled_cursor());
        assert_eq!(fixture.cursor_line(), 12);
    }

    #[test]
    fn a_dragged_caret_keeps_its_column() {
        let mut fixture = Fixture::at(2, 10, 20);
        fixture.follow_scrolled_cursor();
        assert_eq!(fixture.edit().core.cursor_pos().col, 3);
    }

    #[test]
    fn a_report_that_asks_for_no_rows_still_moves_the_host_viewport() {
        let (mut app, entity) = Fixture::scrolling(0, 40);
        app.world_mut().trigger(UiEvent {
            page: entity,
            payload: FileScrollEvent {
                top_row: 120,
                needs_rows: false,
            },
        });

        assert_eq!(
            app.world().get::<FileViewport>(entity).unwrap().top_row,
            120
        );
        assert_eq!(
            crate::host::editor::Edit::read(app.world(), entity)
                .unwrap()
                .core
                .viewport
                .top_row,
            120,
            "screen-relative motions read core.viewport.top_row"
        );
    }

    #[test]
    fn a_report_past_the_end_is_clamped_to_the_last_screenful() {
        let (mut app, entity) = Fixture::scrolling(0, 40);
        app.world_mut().trigger(UiEvent {
            page: entity,
            payload: FileScrollEvent {
                top_row: 9_000,
                needs_rows: true,
            },
        });

        assert_eq!(
            app.world().get::<FileViewport>(entity).unwrap().top_row,
            361
        );
    }

    #[test]
    fn every_laid_out_row_carries_its_line_however_the_window_is_placed() {
        for wrap_columns in [0u16, 12, 100] {
            for collapsed in [false, true] {
                let mut fixture = Fixture::nested_file(400);
                if collapsed {
                    let mut edit = fixture.edit();
                    for header in (0..400).step_by(8) {
                        let _ =
                            crate::host::fold::FoldClosed::from((&mut *edit.folds, header as u32));
                    }
                    edit.sync_fold_view();
                }
                fixture.scrolled(0, wrap_columns);
                let rows = fixture.patch().total_rows;
                for top in (0..rows + 40).step_by(11) {
                    fixture.scrolled(top, wrap_columns);
                    let patch = fixture.patch();
                    assert!(
                        Fixture::paired(&patch),
                        "cols {wrap_columns} collapsed {collapsed} top {top}: {} layouts against {} lines",
                        patch.layouts.len(),
                        patch.lines.len()
                    );
                }
            }
        }
    }

    #[test]
    fn opening_a_line_deep_in_the_file_keeps_the_window_whole() {
        let mut fixture = Fixture::nested_file(400);
        fixture.scrolled(300, 100);
        let mut edit = fixture.edit();
        let at = crate::host::edit::buffer::BufferOffset::from((
            &edit.core.buffer,
            crate::host::edit::buffer::BufferCoords(316, 0),
        ))
        .0;
        edit.core.set_caret(at);

        for command in [
            EditCommand::OpenLine { above: false },
            EditCommand::InsertText("let inserted = 1;".into()),
        ] {
            let mut edit = fixture.edit();
            edit.core.apply(command);
            let (line, _) = {
                let crate::host::edit::buffer::BufferCoords(line, col) =
                    crate::host::edit::buffer::BufferCoords::from((
                        &edit.core.buffer,
                        edit.core.primary().head,
                    ));
                (line, col)
            };
            let _ = crate::host::edit::highlight_cache::HighlightInvalidated::from((
                &mut *edit.hl,
                line.saturating_sub(1),
            ));
            let _ = FoldRegionsUpdated::from((&mut *edit.folds, &edit.core.buffer.rope));
            edit.sync_fold_view();
            assert!(Fixture::paired(&fixture.patch()));
        }
    }
}

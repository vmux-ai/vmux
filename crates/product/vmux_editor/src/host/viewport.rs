use std::mem;

use EditMode::{Visual, VisualBlock, VisualLine};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::editor::{EditMode, WordWrap};
use vmux_cef::prelude::{Browsers, can_emit_to};
use vmux_contract::FileUiStateWrite;
use vmux_contract::event::{
    FileCursorEvent, FileFoldToggle, FileResizeEvent, FileScrollByEvent, FileScrollEvent,
    FileViewportPatch,
};
use vmux_ecs::scroll::{
    EDITOR_OVERSCAN_K, OVERSCAN_CAP, OVERSCAN_FLOOR, Overscan, ScrollWindow, ViewportRows,
};
use vmux_ecs::{Dirty, UiEvent, UiIpcEventPlugin};
use vmux_markdown::Parser as MarkdownParser;
use vmux_path::PathIdentity;

use crate::host::edit::buffer::{BufferCoords, BufferOffset, LineStart};
use crate::host::edit::core::{
    CaretCursorPos, CaretPositions, CaretSet, CellChar, EditCoreReadOnlyItem, PrimarySelection,
    SearchSpans, VisibleSelSpans, WordHighlightSpans,
};
use crate::host::edit::highlight_cache::{HighlightSchemeUpdated, HighlightedLines};
use crate::host::editor::{Edit, EditItem, FileView};
use crate::host::fold::{
    FoldHeaderToggled, FoldIndent, FoldIndentLevel, FoldRegionsUpdated, FoldState, FoldView,
    HidingFoldHeader, LineFoldGutter, LineHidden, StickyFoldHeaders,
};
use crate::host::markdown::ParsedNote;
use crate::host::wrap::{WrapLineAt, WrapPosition, WrapSelections, WrapView, WrapWindow};
use crate::host::{edit::Selection, lsp::manager::LspFolds};
use crate::host::{
    editing::document::{CaretsCollapsed, SearchMatchesRefreshed},
    file_lifecycle::EditorFileLoadedSet,
};
use crate::host::{fold_preferences::FoldSet, highlight::HighlightScheme, keymap::EditorKeymap};
use crate::keymap::{KeymapKind, vim::VimKeymap};
use crate::{lsp::manager::OriginCurrent, rope::LineCount};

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
                    apply_lsp_folds.before(FoldSet::Project),
                ),
            )
            .add_observer(file_resize)
            .add_observer(file_scroll)
            .add_observer(file_fold_toggle)
            .add_observer(render)
            .add_observer(render_cursor);
        let world = app.world_mut();
        if world.query::<&HighlightScheme>().single(world).is_err() {
            world.spawn((
                Name::new("Editor highlight scheme"),
                HighlightScheme::default(),
            ));
        }
    }
}

#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct FileViewport {
    pub(crate) top_row: u32,
    pub(crate) rows: u16,
    pub(crate) wrap_columns: u16,
    pub(crate) word_wrap: WordWrap,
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
        let cursor = CaretCursorPos::from(&edit.core).0;
        let wrap = <&WrapView>::from((&mut *edit, viewport));
        let row = WrapPosition::from((wrap, cursor.line, cursor.col)).0;
        if row < viewport.top_row {
            Self(Some(row))
        } else if row >= viewport.top_row + viewport.rows as u32 {
            Self(Some(row + 1 - viewport.rows as u32))
        } else {
            Self(None)
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ScrolledCursorMoved(pub(crate) bool);

impl From<(&FileViewport, &mut EditItem<'_, '_>)> for ScrolledCursorMoved {
    fn from((viewport, edit): (&FileViewport, &mut EditItem<'_, '_>)) -> Self {
        if viewport.rows == 0 {
            return Self(false);
        }
        let cursor = CaretCursorPos::from(&edit.core).0;
        let top = viewport.top_row;
        let bottom = top + viewport.rows as u32 - 1;
        let wrap = <&WrapView>::from((&mut *edit, viewport));
        let row = WrapPosition::from((wrap, cursor.line, cursor.col)).0;
        let wanted = match row {
            r if r < top => top,
            r if r > bottom => bottom,
            _ => return Self(false),
        };
        let Some(line) = WrapLineAt::from((wrap, wanted)).0 else {
            return Self(false);
        };
        if line == cursor.line {
            return Self(false);
        }
        let col = CellChar::from((&*edit.core.buffer, line as usize, cursor.col)).0;
        let at = BufferOffset::from((&edit.core.buffer, BufferCoords(line as usize, col))).0;
        if matches!(edit.core.mode.value, Visual | VisualLine | VisualBlock) {
            let anchor = PrimarySelection::from(&*edit.core.carets).0.anchor;
            edit.core.carets.selections = vec![Selection { anchor, head: at }];
            return Self(true);
        }
        let _ = CaretsCollapsed::from(&mut edit.core);
        let _ = CaretSet::from((&mut edit.core, at));
        Self(true)
    }
}

const STICKY_SCROLL_DEPTH: usize = 5;

pub(crate) struct ViewportPatch(pub(crate) FileViewportPatch);

impl From<(&FileViewport, &mut EditItem<'_, '_>)> for ViewportPatch {
    fn from((viewport, edit): (&FileViewport, &mut EditItem<'_, '_>)) -> Self {
        let total = LineCount::from(&edit.core.buffer.rope).0 as u32;
        let wrap = <&WrapView>::from((&mut *edit, viewport));
        let (visible, wrap_columns) = (wrap.total_rows, wrap.columns);
        let (visible_first, visible_end) =
            ScrollWindow::from((visible, viewport.top_row, viewport.rows)).into();
        let overscan = Overscan::from((
            viewport.rows,
            EDITOR_OVERSCAN_K,
            OVERSCAN_FLOOR,
            OVERSCAN_CAP,
        ))
        .0;
        let first_row = visible_first.saturating_sub(overscan);
        let end_row = (visible_end + overscan).min(visible);
        let visible_top = WrapLineAt::from((wrap, visible_first)).0;
        let layouts = WrapWindow::from((wrap, first_row, end_row)).0;
        let first_row = layouts.first().map_or(first_row, |line| line.row);
        let mut lines = Vec::with_capacity(layouts.len());
        if let (Some(first), Some(last)) = (layouts.first(), layouts.last()) {
            let (first_line, rope, width) = (
                first.line_no,
                &edit.core.buffer.rope,
                edit.cache.indent_width,
            );
            let mut window = HighlightedLines::from((
                &mut *edit.hl,
                rope,
                first_line as usize,
                last.line_no as usize + 1,
            ))
            .0;
            for layout in &layouts {
                let Some(line) = window.get_mut((layout.line_no - first_line) as usize) else {
                    continue;
                };
                let mut line = mem::take(line);
                line.fold = LineFoldGutter::from((&*edit.folds, layout.line_no)).0;
                line.indent_levels =
                    FoldIndentLevel::from((rope, width, layout.line_no as usize)).0;
                lines.push(line);
            }
        }
        let mut sticky = Vec::new();
        if let Some(top) = visible_top {
            let indent_width = edit.cache.indent_width;
            for header in StickyFoldHeaders::from((&*edit.folds, top, STICKY_SCROLL_DEPTH)).0 {
                let at = header as usize;
                let rope = &edit.core.buffer.rope;
                let mut window = HighlightedLines::from((&mut *edit.hl, rope, at, at + 1)).0;
                if let Some(mut line) = window.drain(..).next() {
                    line.fold = LineFoldGutter::from((&*edit.folds, header)).0;
                    line.indent_levels = FoldIndentLevel::from((rope, indent_width, at)).0;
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
    pub(crate) entity: Entity,
}

impl From<Entity> for ViewportRenderRequest {
    fn from(entity: Entity) -> Self {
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
    if !browsers.as_deref().is_some_and(|b| can_emit_to(b, &entity)) {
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
    mut views: Query<(Edit, &EditorKeymap, &FileViewport), (With<VimKeymap>, With<FileView>)>,
    browsers: Option<NonSend<Browsers>>,
    mut commands: Commands,
) {
    let entity = trigger.entity;
    if !browsers.as_deref().is_some_and(|b| can_emit_to(b, &entity)) {
        return;
    }
    let Ok((mut edit, keymap, viewport)) = views.get_mut(entity) else {
        return;
    };
    let _ = SearchMatchesRefreshed::from(&mut edit.core);
    let total = LineCount::from(&edit.core.buffer.rope).0 as u32;
    let view = FoldView::from((&*edit.folds, total));
    let wrap = <&WrapView>::from((&mut edit, viewport));
    let (first_row, end_row) =
        ScrollWindow::from((wrap.total_rows, viewport.top_row, viewport.rows)).into();
    let overscan = Overscan::from((
        viewport.rows,
        EDITOR_OVERSCAN_K,
        OVERSCAN_FLOOR,
        OVERSCAN_CAP,
    ))
    .0;
    let from = first_row.saturating_sub(overscan);
    let to = end_row.saturating_add(overscan).min(wrap.total_rows);
    let span_first = WrapLineAt::from((wrap, from)).0.unwrap_or(0);
    let last_line = WrapLineAt::from((wrap, to.saturating_sub(1))).0;
    let span_rows = (last_line.unwrap_or(span_first).saturating_sub(span_first) + 1)
        .min(u16::MAX as u32) as u16;
    let core = EditCoreReadOnlyItem::from(&edit.core);
    let source_primary = CaretCursorPos::from(&core).0;
    let mut primary = source_primary;
    let matches = core
        .search
        .cache
        .as_ref()
        .map_or(&[][..], |(_, _, m)| m.as_slice());
    let (mut raw_selections, mut raw_word_highlights, mut raw_search, mut carets) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let _ = VisibleSelSpans::from((&core, span_first, span_rows, &mut raw_selections));
    let _ = WordHighlightSpans::from((&core, span_first, span_rows, &mut raw_word_highlights));
    let _ = SearchSpans::from((&core, matches, span_first, span_rows, &mut raw_search));
    raw_selections.retain(|s| !LineHidden::from((&view, s.line)).0);
    raw_word_highlights.retain(|s| !LineHidden::from((&view, s.line)).0);
    raw_search.retain(|s| !LineHidden::from((&view, s.line)).0);
    let caret = PrimarySelection::from(core.carets).0.head;
    let search_index = matches
        .iter()
        .position(|f| f.contains(&caret) || f.start == caret)
        .map_or(0, |at| at as u32 + 1);
    let (search_total, mode) = (matches.len() as u32, core.mode.value);
    let _ = CaretPositions::from((core.buffer, core.carets.selections.as_slice(), &mut carets));
    carets.retain(|c| !LineHidden::from((&view, c.line)).0);
    let wrap = <&WrapView>::from((&mut edit, viewport));
    WrapPosition(primary.row, primary.col) = WrapPosition::from((wrap, primary.line, primary.col));
    for caret in &mut carets {
        WrapPosition(caret.row, caret.col) = WrapPosition::from((wrap, caret.line, caret.col));
    }
    let mode_label = match keymap.0 {
        KeymapKind::Vim => <&'static str>::from(mode).to_string(),
        KeymapKind::Vscode => String::new(),
    };
    commands.trigger(FileUiStateWrite::from_event(
        entity,
        &FileCursorEvent {
            search_total,
            search_index,
            mode,
            mode_label,
            primary,
            carets,
            selections: WrapSelections::from((wrap, raw_selections.iter().copied())).0,
            source_primary,
            source_selections: raw_selections,
            search: WrapSelections::from((wrap, raw_search.iter().copied())).0,
            word_highlights: WrapSelections::from((wrap, raw_word_highlights.iter().copied())).0,
        },
    ));
    if edit.cache.parsed_note.is_some() {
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
        if edit.cache.parsed_note.is_some() {
            let text = edit.core.buffer.rope.to_string();
            edit.cache.parsed_note = MarkdownParser::try_from(&edit.core.buffer.path)
                .is_ok()
                .then(|| ParsedNote::from((text.as_str(), edit.hl.dark)));
            commands.trigger(super::note::RenderRequest::from(entity));
        }
        commands.trigger(ViewportRenderRequest::from(entity));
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
        (
            viewport.word_wrap,
            viewport.word_wrap_column,
            viewport.top_row,
        ) = (settings.word_wrap, wanted_column, 0);
        let Some(mut edit) = edit else {
            continue;
        };
        let wanted = AutoscrollTarget::from((&*viewport, &mut edit)).0;
        viewport.top_row = showing;
        if viewport.rows > 0 {
            if let Some(scroll) = ViewportScrollDelta::from((&mut *viewport, wanted.unwrap_or(0))).0
                && has_file_view
                && browsers.as_deref().is_some_and(|b| can_emit_to(b, &entity))
            {
                commands.trigger(FileUiStateWrite::from_event(entity, &scroll));
            }
            edit.core.viewport.top_row = viewport.top_row;
        }
        commands.trigger(ViewportRenderRequest::from(entity));
        if has_keymap {
            commands.trigger(CursorRenderRequest::from(entity));
        }
    }
}

fn file_resize(
    trigger: On<UiEvent<FileResizeEvent>>,
    mut views: Query<(&mut FileViewport, Option<Edit>, Has<EditorKeymap>)>,
    mut commands: Commands,
) {
    let (entity, event) = (trigger.event().page, &trigger.event().payload);
    let Ok((mut viewport, edit, has_keymap)) = views.get_mut(entity) else {
        return;
    };
    let rows = ViewportRows::from((event.char_height, event.viewport_height)).0;
    if viewport.rows == rows && viewport.wrap_columns == event.wrap_columns {
        return;
    }
    (viewport.rows, viewport.wrap_columns) = (rows, event.wrap_columns);
    if let Some(mut edit) = edit {
        (edit.core.viewport.rows, edit.core.viewport.top_row) = (viewport.rows, viewport.top_row);
        commands.trigger(ViewportRenderRequest::from(entity));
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
    let (entity, event) = (trigger.event().page, &trigger.event().payload);
    let Ok((mut edit, mut viewport)) = views.get_mut(entity) else {
        return;
    };
    let visible = <&WrapView>::from((&mut edit, &*viewport)).total_rows;
    (viewport.top_row, _) = ScrollWindow::from((visible, event.top_row, viewport.rows)).into();
    edit.core.viewport.top_row = viewport.top_row;
    if !event.needs_rows {
        return;
    }
    commands.trigger(ViewportRenderRequest::from(entity));
    commands.trigger(CursorRenderRequest::from(entity));
}

fn file_fold_toggle(
    trigger: On<UiEvent<FileFoldToggle>>,
    mut views: Query<Edit, (With<EditorKeymap>, With<FileViewport>)>,
    mut commands: Commands,
) {
    let (entity, line) = (trigger.event().page, trigger.event().payload.line);
    let Ok(mut edit) = views.get_mut(entity) else {
        return;
    };
    let caret_line = CaretCursorPos::from(&edit.core).0.line;
    let _ = FoldHeaderToggled::from((&mut *edit.folds, line));
    let () = From::from(&mut edit);
    if let Some(header) = HidingFoldHeader::from((&*edit.folds, caret_line)).0 {
        let at = LineStart::from((&edit.core.buffer, header as usize)).0;
        let _ = CaretSet::from((&mut edit.core, at));
    }
    commands.trigger(ViewportRenderRequest::from(entity));
    commands.trigger(CursorRenderRequest::from(entity));
    let dirty = Dirty::<FoldState>::default();
    commands.entity(entity).insert(dirty);
}

fn apply_lsp_folds(
    mut folds: PopulatedMessageReader<LspFolds>,
    mut views: Query<(Edit, &FileView), (With<EditorKeymap>, With<FileViewport>)>,
    lookup: vmux_lsp::Lookup,
    mut commands: Commands,
) {
    for fold in folds.read() {
        let Ok((mut edit, file)) = views.get_mut(fold.entity) else {
            continue;
        };
        let rev = edit.core.revision.content;
        if PathIdentity::resolve(&file.path) != PathIdentity::resolve(&fold.path)
            || fold.origin.is_some_and(|origin| {
                origin.owner != fold.entity
                    || !OriginCurrent::from((&origin, file.path.as_path(), rev, &lookup)).0
            })
        {
            continue;
        }
        let regions = if fold.regions.is_empty() {
            Vec::from(FoldIndent(&edit.core.buffer.rope))
        } else {
            fold.regions.clone()
        };
        let _ = FoldRegionsUpdated::from((&mut *edit.folds, regions));
        let () = From::from(&mut edit);
        commands.trigger(ViewportRenderRequest::from(fold.entity));
        commands.trigger(CursorRenderRequest::from(fold.entity));
    }
}

#[cfg(test)]
mod tests {
    use std::iter;
    use std::path::PathBuf;

    use crate::rope::Rope;

    use super::*;
    use crate::host::edit::document::Carets;
    use crate::host::edit::highlight_cache::{HighlightCache, HighlightInvalidated};
    use crate::host::edit::{EditCommand, EditMode};
    use crate::host::editor::EditorBundle;
    use crate::host::fold::{FoldClosed, VisibleRowCount, WindowLines};

    struct Fixture {
        world: World,
        entity: Entity,
    }

    impl Fixture {
        fn new(editor: EditorBundle, viewport: FileViewport) -> Self {
            let mut world = World::new();
            let entity = world.spawn((editor, viewport)).id();
            Self { world, entity }
        }

        fn at(cursor_line: usize, top_row: u32, rows: u16) -> Self {
            let text = (0..40).map(|i| format!("line {i}\n")).collect::<String>();
            let path = PathBuf::from("/tmp/scroll.rs");
            let mut core = crate::edit::Document::from((
                path.clone(),
                "Rust".into(),
                text.as_str(),
                EditMode::Normal,
            ));
            core.carets =
                Carets::from(BufferOffset::from((&core.buffer, BufferCoords(cursor_line, 3))).0);
            Self::new(
                EditorBundle::from((
                    core,
                    HighlightCache::from(path.as_path()),
                    FoldState::default(),
                )),
                FileViewport {
                    top_row,
                    rows,
                    wrap_columns: 0,
                    word_wrap: WordWrap::Off,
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
            let core = crate::edit::Document::from((
                path.clone(),
                "Rust".into(),
                text.as_str(),
                EditMode::Normal,
            ));
            let mut folds = FoldState::default();
            let _ = FoldRegionsUpdated::from((&mut folds, &core.buffer.rope));
            let mut fixture = Self::new(
                EditorBundle::from((core, HighlightCache::from(path.as_path()), folds)),
                FileViewport {
                    top_row: 0,
                    rows: 40,
                    wrap_columns: 0,
                    word_wrap: WordWrap::On,
                    word_wrap_column: 80,
                    scroll_revision: 0,
                },
            );
            let () = From::from(&mut fixture.edit());
            fixture
        }

        fn scrolling(top_row: u32, rows: u16) -> (App, Entity) {
            let text = (0..400).map(|i| format!("line {i}\n")).collect::<String>();
            let path = PathBuf::from("/tmp/scroll-report.rs");
            let core = crate::edit::Document::from((
                path.clone(),
                "Rust".into(),
                text.as_str(),
                EditMode::Normal,
            ));
            let edit = EditorBundle::from((
                core,
                HighlightCache::from(path.as_path()),
                FoldState::default(),
            ));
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
                        word_wrap: WordWrap::Off,
                        word_wrap_column: 80,
                        scroll_revision: 0,
                    },
                    EditorKeymap(KeymapKind::Vscode),
                ))
                .id();
            (app, entity)
        }

        fn edit(&mut self) -> EditItem<'_, 'static> {
            Edit::get_mut(&mut self.world, self.entity).unwrap()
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
            CaretCursorPos::from(&EditCoreReadOnlyItem::from(&self.edit().core))
                .0
                .line
        }

        fn patch(&mut self) -> FileViewportPatch {
            let viewport = self.viewport();
            let mut edit = self.edit();
            ViewportPatch::from((&viewport, &mut edit)).0
        }

        fn paired(patch: &FileViewportPatch) -> bool {
            patch.lines.len() == patch.layouts.len()
                && iter::zip(&patch.lines, &patch.layouts)
                    .all(|(line, layout)| line.line_no == layout.line_no)
        }
    }

    #[test]
    fn collapsed_region_is_hidden_from_the_window() {
        let rope = Rope::from("fn a() {\n    x;\n    y;\n}\nz;\n");
        let mut folds = FoldState::default();
        let _ = FoldRegionsUpdated::from((&mut folds, &rope));
        let _ = FoldClosed::from((&mut folds, 0));
        let view = FoldView::from((&folds, LineCount::from(&rope).0 as u32));
        let visible = WindowLines::from((&view, 0, VisibleRowCount::from(&view).0)).0;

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
        assert_eq!(
            CaretCursorPos::from(&EditCoreReadOnlyItem::from(&fixture.edit().core))
                .0
                .col,
            3
        );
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
            Edit::read(app.world(), entity)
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
                        let _ = FoldClosed::from((&mut *edit.folds, header as u32));
                    }
                    let () = From::from(&mut edit);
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
        let at = BufferOffset::from((&edit.core.buffer, BufferCoords(316, 0))).0;
        edit.core.set_caret(at);

        for command in [
            EditCommand::OpenLine { above: false },
            EditCommand::InsertText("let inserted = 1;".into()),
        ] {
            let mut edit = fixture.edit();
            edit.core.apply(command);
            let (line, _) = {
                let BufferCoords(line, col) =
                    BufferCoords::from((&edit.core.buffer, edit.core.primary().head));
                (line, col)
            };
            let _ = HighlightInvalidated::from((&mut *edit.hl, line.saturating_sub(1)));
            let _ = FoldRegionsUpdated::from((&mut *edit.folds, &edit.core.buffer.rope));
            let () = From::from(&mut edit);
            assert!(Fixture::paired(&fixture.patch()));
        }
    }
}

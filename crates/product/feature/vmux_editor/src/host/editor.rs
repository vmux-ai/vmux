use std::path::{Path, PathBuf};

use bevy_ecs::prelude::*;

use super::wrap::WrapView;
use crate::host::edit::EditCore;
use crate::host::edit::highlight_cache::HighlightCache;
use crate::host::markdown::ParsedNote;
use crate::host::viewport::FileViewport;

#[derive(Component, Clone, Debug)]
#[require(
    vmux_ecs::FileUiStateUpdates,
    vmux_ecs::page::HandlesPaneFontZoom,
    super::address::AddressSource,
    FileDocumentRevision,
    crate::host::panel::FilePanel,
    crate::host::directory::FileDirectoryNavigation,
    crate::host::editing::FileFindState
)]
pub struct FileView {
    pub path: PathBuf,
}

#[derive(EntityEvent)]
pub(crate) struct FileNavigateRequest {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) path: PathBuf,
    pub(crate) top_line: u32,
    pub(crate) page_url: Option<String>,
}

impl FileNavigateRequest {
    pub(crate) fn new(entity: Entity, path: PathBuf, top_line: u32) -> Self {
        Self {
            entity,
            path,
            top_line,
            page_url: None,
        }
    }

    pub(crate) fn with_page_url(mut self, page_url: String) -> Self {
        self.page_url = Some(page_url);
        self
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FileDocumentRevision(pub(crate) u64);

impl Default for FileDocumentRevision {
    fn default() -> Self {
        Self(1)
    }
}

pub(crate) struct FileDocumentRevisionMut<'a>(pub(crate) &'a mut FileDocumentRevision);

impl FileDocumentRevisionMut<'_> {
    pub(crate) fn advance(self) {
        self.0.0 = self.0.0.wrapping_add(1).max(1);
    }
}

#[derive(Clone, Copy)]
pub(crate) struct FileViewOps<'a>(pub(crate) &'a FileView);

impl FileViewOps<'_> {
    pub(super) fn url(self) -> String {
        url::Url::from_file_path(&self.0.path)
            .map(|url| url.to_string())
            .unwrap_or_else(|_| format!("file://{}", self.0.path.to_string_lossy()))
    }

    pub(crate) fn display_path(self) -> String {
        if let Ok(cwd) = std::env::current_dir()
            && let Ok(relative) = self.0.path.strip_prefix(&cwd)
        {
            return relative.to_string_lossy().to_string();
        }
        if let Some(home) = std::env::home_dir()
            && let Ok(relative) = self.0.path.strip_prefix(&home)
        {
            return format!("~/{}", relative.to_string_lossy());
        }
        self.0.path.to_string_lossy().to_string()
    }

    pub(crate) fn directory_title(self) -> String {
        if let Some(home) = std::env::home_dir()
            && let Ok(relative) = self.0.path.strip_prefix(&home)
        {
            return Path::new("~").join(relative).to_string_lossy().into_owned();
        }
        self.0.path.to_string_lossy().into_owned()
    }

    pub(crate) fn page_title(self) -> String {
        if self.0.path.is_dir() {
            return self.directory_title();
        }
        self.0
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.0.path.to_string_lossy().into_owned())
    }

    pub(crate) fn page_icon(self) -> vmux_api::PageIcon {
        let path = self.0.path.to_string_lossy();
        vmux_api::PageIcon::favicon(
            vmux_ui::file_icon::FilePath(&path)
                .icon(self.0.path.is_dir())
                .favicon(),
        )
    }

    pub(crate) fn raw_media_url(self) -> String {
        let mut url = self.url();
        url.push_str("?vmux-raw=1");
        url
    }

    pub(crate) fn document_kind(self) -> vmux_ecs::event::FileDocumentKind {
        if ParsedNote::supports(&self.0.path) {
            vmux_ecs::event::FileDocumentKind::Markdown
        } else if crate::host::config_form::ConfigPath(&self.0.path)
            .format()
            .is_some()
        {
            vmux_ecs::event::FileDocumentKind::Config
        } else {
            vmux_ecs::event::FileDocumentKind::Text
        }
    }
}

pub(crate) struct FileViewMut<'a>(pub(crate) &'a mut FileView);

impl FileViewMut<'_> {
    pub(crate) fn replace_path(
        &mut self,
        path: PathBuf,
        revision: &mut FileDocumentRevision,
    ) -> PathBuf {
        if self.0.path != path {
            FileDocumentRevisionMut(revision).advance();
        }
        std::mem::replace(&mut self.0.path, path)
    }
}

#[derive(Component)]
pub struct Editor {
    indent_width: u16,
    parsed_note: Option<ParsedNote>,
    wrap_generation: u64,
    wrap_cache: Option<CachedWrapView>,
}

#[derive(Clone, Copy)]
pub(crate) struct EditorOps<'a>(pub(crate) &'a Editor);

impl<'a> EditorOps<'a> {
    pub(super) fn note_blocks(self) -> Option<&'a [vmux_ecs::event::NoteBlock]> {
        self.0
            .parsed_note
            .as_ref()
            .map(|note| note.blocks.as_slice())
    }

    #[cfg(test)]
    pub(crate) fn read(world: &World, entity: Entity) -> Option<EditReadOnlyItem<'_, 'static>> {
        world
            .get_entity(entity)
            .ok()?
            .get_components::<EditReadOnly>()
            .ok()
    }

    #[cfg(test)]
    pub(crate) fn get_mut(world: &mut World, entity: Entity) -> Option<EditItem<'_, 'static>> {
        world
            .get_entity_mut(entity)
            .ok()?
            .into_components_mut::<Edit>()
            .ok()
    }
}

#[derive(Bundle)]
pub(crate) struct EditorBundle {
    pub core: crate::edit::Document,
    pub hl: HighlightCache,
    pub folds: crate::fold::FoldState,
    pub cache: Editor,
}

impl EditorBundle {
    pub(crate) fn new(
        core: crate::edit::Document,
        hl: HighlightCache,
        folds: crate::fold::FoldState,
    ) -> Self {
        let parsed_note = ParsedNote::supports(&core.buffer.path).then(|| {
            ParsedNote::parse_with_scheme(
                &crate::host::edit::buffer::TextBufferOps(&core.buffer).text(),
                crate::host::edit::highlight_cache::HighlightCacheOps(&hl).is_dark(),
            )
        });
        let indent_width = crate::shape::BufferShape::detect(&core.buffer.rope)
            .indent
            .width;
        Self {
            core,
            hl,
            folds,
            cache: Editor {
                indent_width,
                parsed_note,
                wrap_generation: 0,
                wrap_cache: None,
            },
        }
    }
}

#[derive(bevy_ecs::query::QueryData)]
#[query_data(mutable)]
pub(crate) struct Edit {
    pub core: EditCore,
    pub hl: &'static mut HighlightCache,
    pub folds: &'static mut crate::fold::FoldState,
    pub cache: &'static mut Editor,
}

impl EditItem<'_, '_> {
    pub(crate) fn is_changed(&self) -> bool {
        self.core.buffer.is_changed()
            || self.core.carets.is_changed()
            || self.folds.is_changed()
            || self.cache.is_changed()
    }

    pub(super) fn is_note(&self) -> bool {
        self.cache.parsed_note.is_some()
    }

    pub(crate) fn indent_width(&self) -> u16 {
        self.cache.indent_width
    }

    pub(crate) fn wrapped_view<'a>(&'a mut self, viewport: &FileViewport) -> &'a WrapView {
        let stale = self.cache.wrap_cache.as_ref().is_none_or(|cache| {
            cache.generation != self.cache.wrap_generation
                || cache.mode != viewport.word_wrap
                || cache.viewport_columns != viewport.wrap_columns
                || cache.word_wrap_column != viewport.word_wrap_column
        });
        if stale {
            let total =
                crate::host::edit::buffer::TextBufferOps(&self.core.buffer).len_lines() as u32;
            let folds = crate::host::fold::FoldStateOps(&self.folds).view(total);
            self.cache.wrap_cache = Some(CachedWrapView {
                generation: self.cache.wrap_generation,
                mode: viewport.word_wrap,
                viewport_columns: viewport.wrap_columns,
                word_wrap_column: viewport.word_wrap_column,
                view: WrapView::new(
                    &self.core.buffer.rope,
                    &folds,
                    viewport.word_wrap,
                    viewport.wrap_columns,
                    viewport.word_wrap_column,
                ),
            });
        }
        &self.cache.wrap_cache.as_ref().expect("wrap cache").view
    }

    pub(crate) fn sync_fold_view(&mut self) {
        let total = crate::host::edit::buffer::TextBufferOps(&self.core.buffer).len_lines() as u32;
        self.core.viewport.fold_view = crate::host::fold::FoldStateOps(&self.folds).view(total);
        self.cache.wrap_generation = self.cache.wrap_generation.wrapping_add(1);
    }

    pub(super) fn set_shape(&mut self, shape: crate::shape::BufferShape) {
        self.cache.indent_width = shape.indent.width;
    }

    pub(super) fn refresh_parsed_note(&mut self) {
        self.cache.parsed_note = ParsedNote::supports(&self.core.buffer.path).then(|| {
            ParsedNote::parse_with_scheme(
                &crate::host::edit::buffer::TextBufferOps(&self.core.buffer).text(),
                crate::host::edit::highlight_cache::HighlightCacheOps(&self.hl).is_dark(),
            )
        });
    }
}

impl EditReadOnlyItem<'_, '_> {
    pub(crate) fn parsed_note(&self) -> Option<ParsedNote> {
        self.cache.parsed_note.clone()
    }

    pub(crate) fn cursor_line(&self) -> u32 {
        self.core.cursor_pos().line
    }
}

struct CachedWrapView {
    generation: u64,
    mode: vmux_api::editor::WordWrap,
    viewport_columns: u16,
    word_wrap_column: u16,
    view: WrapView,
}

#[cfg(test)]
mod tests;

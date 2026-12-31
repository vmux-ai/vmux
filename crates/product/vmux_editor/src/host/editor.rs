use std::env;
use std::fmt;
use std::mem;
use std::path::{Path, PathBuf};

use bevy_ecs::prelude::*;
use vmux_api::editor::WordWrap;
use vmux_contract::event::{ConfigFormat, FileDocumentKind};
use vmux_markdown::Parser as MarkdownParser;
#[cfg(feature = "ui")]
use vmux_ui::file_icon::{FileIcon, FilePath};

use super::wrap::WrapView;
use crate::host::config_form::ConfigPath;
use crate::host::edit::EditCore;
use crate::host::edit::highlight_cache::HighlightCache;
use crate::host::fold::FoldView;
use crate::host::markdown::ParsedNote;
use crate::host::viewport::FileViewport;
use crate::rope::LineCount;

#[derive(Component, Clone, Debug)]
#[require(
    vmux_contract::FileUiStateUpdates,
    vmux_contract::page::HandlesPaneFontZoom,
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

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FileDocumentRevision(pub(crate) u64);

impl Default for FileDocumentRevision {
    fn default() -> Self {
        Self(1)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct FileViewPath<'a>(pub(crate) &'a Path);

impl From<FileViewPath<'_>> for String {
    fn from(path: FileViewPath<'_>) -> Self {
        url::Url::from_file_path(path.0)
            .map(|url| url.to_string())
            .unwrap_or_else(|_| format!("file://{}", path.0.to_string_lossy()))
    }
}

impl fmt::Display for FileViewPath<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_dir() {
            if let Some(home) = env::home_dir()
                && let Ok(relative) = self.0.strip_prefix(&home)
            {
                return f.write_str(&Path::new("~").join(relative).to_string_lossy());
            }
            return f.write_str(&self.0.to_string_lossy());
        }
        match self.0.file_name() {
            Some(name) => f.write_str(&name.to_string_lossy()),
            None => f.write_str(&self.0.to_string_lossy()),
        }
    }
}

impl From<FileViewPath<'_>> for vmux_api::PageIcon {
    fn from(path: FileViewPath<'_>) -> Self {
        #[cfg(feature = "ui")]
        {
            let value = path.0.to_string_lossy();
            Self::from(String::from(FileIcon::from((
                FilePath(&value),
                path.0.is_dir(),
            ))))
        }
        #[cfg(not(feature = "ui"))]
        {
            Self::Builtin(if path.0.is_dir() {
                vmux_api::BuiltinIcon::Files
            } else {
                vmux_api::BuiltinIcon::Code
            })
        }
    }
}

impl From<FileViewPath<'_>> for FileDocumentKind {
    fn from(path: FileViewPath<'_>) -> Self {
        if MarkdownParser::try_from(path.0).is_ok() {
            Self::Markdown
        } else if ConfigFormat::try_from(ConfigPath(path.0)).is_ok() {
            Self::Config
        } else {
            Self::Text
        }
    }
}

impl From<(&mut FileView, &mut FileDocumentRevision, PathBuf)> for FileView {
    fn from((view, revision, path): (&mut FileView, &mut FileDocumentRevision, PathBuf)) -> Self {
        if view.path != path {
            revision.0 = revision.0.wrapping_add(1).max(1);
        }
        Self {
            path: mem::replace(&mut view.path, path),
        }
    }
}

#[derive(Component)]
pub struct Editor {
    pub(crate) indent_width: u16,
    pub(crate) parsed_note: Option<ParsedNote>,
    pub(crate) wrap_generation: u64,
    wrap_cache: Option<CachedWrapView>,
}

#[derive(Bundle)]
pub(crate) struct EditorBundle {
    pub core: crate::edit::Document,
    pub hl: HighlightCache,
    pub folds: crate::fold::FoldState,
    pub cache: Editor,
}

impl
    From<(
        crate::edit::Document,
        HighlightCache,
        crate::fold::FoldState,
    )> for EditorBundle
{
    fn from(
        (core, hl, folds): (
            crate::edit::Document,
            HighlightCache,
            crate::fold::FoldState,
        ),
    ) -> Self {
        let parsed_note = MarkdownParser::try_from(&core.buffer.path)
            .is_ok()
            .then(|| ParsedNote::from((core.buffer.rope.to_string().as_str(), hl.dark)));
        let indent_width = crate::shape::BufferShape::from(&core.buffer.rope)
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

#[cfg(test)]
impl Edit {
    pub(crate) fn read(world: &World, entity: Entity) -> Option<EditReadOnlyItem<'_, 'static>> {
        world
            .get_entity(entity)
            .ok()?
            .get_components::<EditReadOnly>()
            .ok()
    }

    pub(crate) fn get_mut(world: &mut World, entity: Entity) -> Option<EditItem<'_, 'static>> {
        world
            .get_entity_mut(entity)
            .ok()?
            .into_components_mut::<Edit>()
            .ok()
    }
}

impl<'a> From<(&'a mut EditItem<'_, '_>, &FileViewport)> for &'a WrapView {
    fn from((edit, viewport): (&'a mut EditItem<'_, '_>, &FileViewport)) -> Self {
        let stale = edit.cache.wrap_cache.as_ref().is_none_or(|cache| {
            cache.generation != edit.cache.wrap_generation
                || cache.mode != viewport.word_wrap
                || cache.viewport_columns != viewport.wrap_columns
                || cache.word_wrap_column != viewport.word_wrap_column
        });
        let generation = edit.cache.wrap_generation;
        if stale {
            edit.cache.wrap_cache = None;
        }
        let cached = edit.cache.wrap_cache.get_or_insert_with(|| {
            let total = LineCount::from(&edit.core.buffer.rope).0 as u32;
            let folds = FoldView::from((&*edit.folds, total));
            CachedWrapView {
                generation,
                mode: viewport.word_wrap,
                viewport_columns: viewport.wrap_columns,
                word_wrap_column: viewport.word_wrap_column,
                view: WrapView::from((
                    &edit.core.buffer.rope,
                    &folds,
                    viewport.word_wrap,
                    viewport.wrap_columns,
                    viewport.word_wrap_column,
                )),
            }
        });
        &cached.view
    }
}

impl From<&mut EditItem<'_, '_>> for () {
    fn from(edit: &mut EditItem<'_, '_>) -> Self {
        let total = LineCount::from(&edit.core.buffer.rope).0 as u32;
        edit.core.viewport.fold_view = FoldView::from((&*edit.folds, total));
        edit.cache.wrap_generation = edit.cache.wrap_generation.wrapping_add(1);
    }
}

struct CachedWrapView {
    generation: u64,
    mode: WordWrap,
    viewport_columns: u16,
    word_wrap_column: u16,
    view: WrapView,
}

#[cfg(test)]
mod tests;

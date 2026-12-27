use vmux_api::UiStateProjection;
use vmux_api::git::FileGitState;
use vmux_api::knowledge::{KnowledgeKanbanState, MarkdownRevisionDiffState};

use super::{
    ExplorerFocusEvent, ExplorerNotice, ExplorerPanelEvent, ExplorerPromptState,
    ExplorerSearchEvent, ExplorerTreeEvent, FileBreadcrumbState, FileCheckoutState,
    FileCodeActions, FileConfigEvent, FileCursorEvent, FileDiagnostics, FileDirectoryState,
    FileDirtyEvent, FileDocumentKind, FileEditNotice, FileEncodingEvent, FileErrorEvent,
    FileFindEvent, FileHoverState, FileKeymapEvent, FileLspStatus, FileMediaEvent, FileMetaEvent,
    FileNoteEvent, FilePanelState, FilePreviewState, FileRenameState, FileScrollByEvent,
    FileShapeEvent, FileThemeEvent, FileTidyState, FileViewMode, FileViewModeEvent,
    FileViewportPatch, LspInstallNotice, OpenEditorsEvent, OutlineEvent,
};

#[vmux_api::ui_state_patch(Default)]
pub struct FileUiStatePatch {
    pub checkout: Option<FileCheckoutState>,
    pub meta: Option<FileMetaEvent>,
    pub viewport: Option<FileViewportPatch>,
    pub note: Option<FileNoteEvent>,
    pub config: Option<FileConfigEvent>,
    pub error: Option<FileErrorEvent>,
    pub scroll_by: Option<FileScrollByEvent>,
    pub directory: Option<FileDirectoryState>,
    pub kanban: Option<KnowledgeKanbanState>,
    pub markdown_diff: Option<MarkdownRevisionDiffState>,
    pub breadcrumb: Option<FileBreadcrumbState>,
    pub theme: Option<FileThemeEvent>,
    pub preview: Option<FilePreviewState>,
    pub media: Option<FileMediaEvent>,
    pub cursor: Option<FileCursorEvent>,
    pub dirty: Option<FileDirtyEvent>,
    pub view_mode: Option<FileViewModeEvent>,
    pub keymap: Option<FileKeymapEvent>,
    pub shape: Option<FileShapeEvent>,
    pub encoding: Option<FileEncodingEvent>,
    pub tidy: Option<FileTidyState>,
    pub explorer_tree: Option<ExplorerTreeEvent>,
    pub explorer_focus: Option<ExplorerFocusEvent>,
    pub explorer_notice: Option<ExplorerNotice>,
    pub open_editors: Option<OpenEditorsEvent>,
    pub outline: Option<OutlineEvent>,
    pub explorer_panel: Option<ExplorerPanelEvent>,
    pub explorer_search: Option<ExplorerSearchEvent>,
    pub explorer_prompt: Option<ExplorerPromptState>,
    pub diagnostics: Option<FileDiagnostics>,
    pub lsp_status: Option<FileLspStatus>,
    pub lsp_install_notice: Option<LspInstallNotice>,
    pub hover: Option<FileHoverState>,
    pub code_actions: Option<FileCodeActions>,
    pub edit_notice: Option<FileEditNotice>,
    pub rename: Option<FileRenameState>,
    pub panel: Option<FilePanelState>,
    pub git_state: Option<FileGitState>,
    pub find: Option<FileFindEvent>,
}

#[vmux_api::ui_state(Default, patch = FileUiStatePatch, version = 7)]
pub struct FileUiState {
    pub document: FileDocumentUiState,
    pub viewport: FileViewportUiState,
    pub explorer: FileExplorerUiState,
    pub language: FileLanguageUiState,
    pub panel: FilePanelUiState,
    pub git: FileGitUiState,
}

#[vmux_api::contract(Default)]
pub struct FileDocumentUiState {
    pub checkout: Option<FileCheckoutState>,
    pub meta: Option<FileMetaEvent>,
    pub note: Option<FileNoteEvent>,
    pub config: Option<FileConfigEvent>,
    pub error: Option<FileErrorEvent>,
    pub directory: Option<FileDirectoryState>,
    pub kanban: Option<KnowledgeKanbanState>,
    pub markdown_diff: Option<MarkdownRevisionDiffState>,
    pub breadcrumb: FileBreadcrumbState,
    pub theme: Option<FileThemeEvent>,
    pub preview: Option<FilePreviewState>,
    pub media: Option<FileMediaEvent>,
    pub dirty: Option<FileDirtyEvent>,
    pub view_mode: Option<FileViewModeEvent>,
    pub shape: Option<FileShapeEvent>,
    pub encoding: Option<FileEncodingEvent>,
    pub edit_notice: FileEditNotice,
}

#[vmux_api::contract(Default)]
pub struct FileViewportUiState {
    pub content: Option<FileViewportPatch>,
    pub scroll_by: Option<FileScrollByEvent>,
    pub cursor: Option<FileCursorEvent>,
    pub keymap: Option<FileKeymapEvent>,
    pub find: Option<FileFindEvent>,
}

#[vmux_api::contract(Default)]
pub struct FileExplorerUiState {
    pub tidy: FileTidyState,
    pub explorer_tree: Option<ExplorerTreeEvent>,
    pub explorer_focus: Option<ExplorerFocusEvent>,
    pub explorer_notice: ExplorerNotice,
    pub open_editors: Option<OpenEditorsEvent>,
    pub outline: Option<OutlineEvent>,
    pub explorer_panel: Option<ExplorerPanelEvent>,
    pub explorer_search: ExplorerSearchEvent,
    pub explorer_prompt: ExplorerPromptState,
}

#[vmux_api::contract(Default)]
pub struct FileLanguageUiState {
    pub diagnostics: Option<FileDiagnostics>,
    pub lsp_status: Option<FileLspStatus>,
    pub lsp_install_notice: LspInstallNotice,
    pub hover: FileHoverState,
    pub code_actions: Option<FileCodeActions>,
    pub rename: FileRenameState,
}

#[vmux_api::contract(Default)]
pub struct FilePanelUiState {
    pub panel: Option<FilePanelState>,
}

#[vmux_api::contract(Default)]
pub struct FileGitUiState {
    pub git_state: Option<FileGitState>,
}

impl UiStateProjection<FileUiStatePatch> for FileUiState {
    fn navigation_seed(&self) -> Option<Self> {
        let mut next = Self::default();
        next.document.theme = self.document.theme.clone();
        next.document.view_mode = self.document.view_mode;
        next.viewport.keymap = self.viewport.keymap;
        next.explorer.explorer_panel = self.explorer.explorer_panel;
        next.explorer.open_editors = self.explorer.open_editors.clone();
        Some(next)
    }

    fn navigation_ready(&self) -> bool {
        if self.document.directory.is_some()
            || self.document.media.is_some()
            || self.document.error.is_some()
        {
            return true;
        }
        let Some(meta) = self.document.meta.as_ref() else {
            return false;
        };
        let note = meta.kind == FileDocumentKind::Markdown
            && self
                .document
                .view_mode
                .as_ref()
                .is_none_or(|view| view.mode == FileViewMode::Note);
        if note {
            self.document.note.is_some()
        } else {
            self.viewport.content.is_some()
        }
    }

    fn apply(&mut self, mut patch: FileUiStatePatch) {
        if let Some(checkout) = patch.checkout.take() {
            self.document.checkout = Some(checkout);
        }
        if let Some(meta) = patch.meta.as_ref()
            && self
                .document
                .meta
                .as_ref()
                .is_none_or(|current| current.revision != meta.revision)
        {
            let _ = FileUiStateReset::from((&mut *self, meta));
            self.document.kanban = None;
            self.document.markdown_diff = None;
        }
        let _ = FileUiStateDocumentApplier::from((&mut self.document, &mut patch));
        if let Some(kanban) = patch.kanban.take() {
            self.document.kanban = Some(kanban);
        }
        if let Some(markdown_diff) = patch.markdown_diff.take() {
            self.document.markdown_diff = Some(markdown_diff);
        }
        let _ = FileUiStatePanelsApplier::from((&mut *self, &mut patch));
        if patch.panel.is_some() {
            self.panel.panel = patch.panel;
        }
        if patch.git_state.is_some() {
            self.git.git_state = patch.git_state;
        }
    }
}

struct FileUiStateReset;

impl From<(&mut FileUiState, &FileMetaEvent)> for FileUiStateReset {
    fn from((state, meta): (&mut FileUiState, &FileMetaEvent)) -> Self {
        if state
            .document
            .checkout
            .as_ref()
            .is_some_and(|checkout| checkout.path != meta.abs_path)
        {
            state.document.checkout = None;
        }
        state.viewport.content = None;
        state.document.note = None;
        state.document.config = None;
        state.document.error = None;
        state.viewport.scroll_by = None;
        state.document.directory = None;
        state.document.breadcrumb = FileBreadcrumbState::default();
        state.document.preview = None;
        state.document.media = None;
        state.viewport.cursor = None;
        state.document.dirty = None;
        state.document.shape = None;
        state.document.encoding = None;
        state.explorer.tidy = FileTidyState::default();
        state.explorer.outline = None;
        state.explorer.explorer_notice = ExplorerNotice::default();
        state.explorer.explorer_search = ExplorerSearchEvent::default();
        state.explorer.explorer_prompt = ExplorerPromptState::default();
        state.language.diagnostics = None;
        state.language.lsp_status = None;
        state.language.lsp_install_notice = LspInstallNotice::default();
        state.language.hover = FileHoverState::default();
        state.language.code_actions = None;
        state.document.edit_notice = FileEditNotice::default();
        state.language.rename = FileRenameState::default();
        state.panel.panel = None;
        state.git.git_state = None;
        Self
    }
}

struct FileUiStateDocumentApplier;

impl From<(&mut FileDocumentUiState, &mut FileUiStatePatch)> for FileUiStateDocumentApplier {
    fn from((doc, patch): (&mut FileDocumentUiState, &mut FileUiStatePatch)) -> Self {
        if let Some(meta) = patch.meta.take() {
            doc.meta = Some(meta);
        }
        if let Some(note) = patch.note.take() {
            doc.note = Some(note);
        }
        if let Some(config) = patch.config.take() {
            doc.config = Some(config);
        }
        if let Some(error) = patch.error.take() {
            doc.error = Some(error);
        }
        if let Some(directory) = patch.directory.take() {
            doc.error = None;
            doc.media = None;
            doc.preview = None;
            doc.directory = Some(directory);
        }
        if let Some(breadcrumb) = patch.breadcrumb.take() {
            doc.breadcrumb = breadcrumb;
        }
        if let Some(theme) = patch.theme.take() {
            doc.theme = Some(theme);
        }
        if let Some(preview) = patch.preview.take() {
            doc.preview = Some(preview);
        }
        if let Some(media) = patch.media.take() {
            doc.error = None;
            doc.directory = None;
            doc.preview = None;
            doc.media = Some(media);
        }
        if let Some(dirty) = patch.dirty.take() {
            doc.dirty = Some(dirty);
        }
        if let Some(view_mode) = patch.view_mode.take() {
            doc.view_mode = Some(view_mode);
        }
        if let Some(shape) = patch.shape.take() {
            doc.shape = Some(shape);
        }
        if let Some(encoding) = patch.encoding.take() {
            doc.encoding = Some(encoding);
        }
        if let Some(notice) = patch.edit_notice.take() {
            doc.edit_notice = notice;
        }
        Self
    }
}

struct FileUiStatePanelsApplier;

impl From<(&mut FileUiState, &mut FileUiStatePatch)> for FileUiStatePanelsApplier {
    fn from((state, patch): (&mut FileUiState, &mut FileUiStatePatch)) -> Self {
        let vp = &mut state.viewport;
        if let Some(viewport) = patch.viewport.take() {
            vp.content = Some(viewport);
        }
        if let Some(scroll_by) = patch.scroll_by.take() {
            vp.scroll_by = Some(scroll_by);
        }
        if let Some(cursor) = patch.cursor.take() {
            vp.cursor = Some(cursor);
        }
        if let Some(keymap) = patch.keymap.take() {
            vp.keymap = Some(keymap);
        }
        if let Some(find) = patch.find.take() {
            vp.find = Some(find);
        }
        let ex = &mut state.explorer;
        if let Some(tidy) = patch.tidy.take() {
            ex.tidy = tidy;
        }
        if let Some(tree) = patch.explorer_tree.take() {
            ex.explorer_tree = Some(tree);
        }
        if let Some(focus) = patch.explorer_focus.take() {
            ex.explorer_focus = Some(focus);
        }
        if let Some(notice) = patch.explorer_notice.take() {
            ex.explorer_notice = notice;
        }
        if let Some(editors) = patch.open_editors.take() {
            ex.open_editors = Some(editors);
        }
        if let Some(outline) = patch.outline.take() {
            ex.outline = Some(outline);
        }
        if let Some(panel) = patch.explorer_panel.take() {
            ex.explorer_panel = Some(panel);
        }
        if let Some(search) = patch.explorer_search.take() {
            ex.explorer_search = search;
        }
        if let Some(prompt) = patch.explorer_prompt.take() {
            ex.explorer_prompt = prompt;
        }
        let lang = &mut state.language;
        if let Some(diagnostics) = patch.diagnostics.take() {
            lang.diagnostics = Some(diagnostics);
        }
        if let Some(status) = patch.lsp_status.take() {
            lang.lsp_status = Some(status);
        }
        if let Some(notice) = patch.lsp_install_notice.take() {
            lang.lsp_install_notice = notice;
        }
        if let Some(hover) = patch.hover.take() {
            lang.hover = hover;
        }
        if let Some(actions) = patch.code_actions.take() {
            lang.code_actions = Some(actions);
        }
        if let Some(rename) = patch.rename.take() {
            lang.rename = rename;
        }
        Self
    }
}

#[cfg(test)]
mod tests {
    use rkyv::rancor::Error as RkyvError;
    use vmux_api::UiState;

    use super::*;

    #[test]
    fn patches_build_a_retained_tree() {
        let event = <FileUiState as UiState>::from_updates(
            None,
            vec![
                FileMetaEvent {
                    revision: 1,
                    path: "src/lib.rs".into(),
                    abs_path: "/repo/src/lib.rs".into(),
                    kind: FileDocumentKind::Text,
                    language: "Rust".into(),
                    total_lines: 12,
                    indent: Default::default(),
                    line_ending: Default::default(),
                    encoding: Default::default(),
                }
                .into(),
                FileDirtyEvent { dirty: true }.into(),
            ],
        );
        let bytes = rkyv::to_bytes::<RkyvError>(&event).unwrap();
        let decoded = rkyv::from_bytes::<FileUiState, RkyvError>(&bytes).unwrap();
        assert!(decoded.document.meta.is_some());
        assert!(decoded.document.dirty.unwrap().dirty);
    }
}

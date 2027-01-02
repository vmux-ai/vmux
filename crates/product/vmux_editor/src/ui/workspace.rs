#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_api::address::PageAddressUiState;
use vmux_api::input::KeyClaimsUiState;
use vmux_api::media::MediaKind;
use vmux_api::page_location::PageLocationUiState;
use vmux_contract::event::*;
use vmux_contract::git_ui::{DiffRevealRequest, HunkRequest};
use vmux_git::ui::{DiffCallbacks, DiffView};
use vmux_ui::directory::DirectoryKeys;
use vmux_ui::file_icon::{FileIcon, FilePath};
use vmux_ui::focus::FocusClaim;
use vmux_ui::hooks::{KeyClaimed, send, use_theme, use_ui_state};
use vmux_ui::i18n::translate;
use vmux_ui::media::MediaElement;
use vmux_ui::transport::HostEffect;

use crate::event::ExplorerSearchPaginationUiState;

use super::explorer::SidebarView;
use super::input::{EditorFocus, EditorInput};
use super::markdown_diff::MarkdownRevisionDiffView;
use super::menu::{EditorContextMenu, ReferencesPanel};
use super::sidebar::{ExplorerSidebar, PaneWidth};
use super::state::{FileUi, FileUiRevision};
use super::status::EncodingRecovery;
use super::text_geometry::{CellMetrics, GutterWidth};
use config_pane::WorkspaceConfigPane;
use effects::use_workspace_effects;
use frame::{
    EditorHeader, WorkspaceDirPane, WorkspaceFooter, WorkspaceMediaPane, WorkspaceNotices,
};
use model::use_workspace_state;
use note_pane::WorkspaceNotePane;
use text_pane::WorkspaceTextPane;

mod config_pane;
mod effects;
mod frame;
mod model;
mod note_pane;
mod signals;
mod text_pane;
mod theme;

#[component]
pub fn Page() -> Element {
    use_theme();
    use_ui_state::<PageAddressUiState>();
    use_ui_state::<PageLocationUiState>();
    use_ui_state::<KeyClaimsUiState>();
    use_ui_state::<ExplorerSearchPaginationUiState>();
    use_ui_state::<FileUiState>();
    rsx! { EditorWorkspace {} }
}

#[component]
fn EditorWorkspace() -> Element {
    let ui = FileUi::from(());
    let document_revision = FileUiRevision::from(ui).0();
    let ws = use_workspace_state(ui);
    use_context_provider(|| ws);
    use_workspace_effects(ws);

    let mut cell_dims = ws.vp.cell_dims;
    let mut note_dragging = ws.cn.note_dragging;
    let mut editor_dragging = ws.vp.editor_dragging;
    let mut editor_drag_origin = ws.vp.editor_drag_origin;
    let directory_keys = DirectoryKeys {
        on_next: EventHandler::new(move |_| {
            let _ = send(&FileDirectoryNextRequest);
        }),
        on_previous: EventHandler::new(move |_| {
            let _ = send(&FileDirectoryPreviousRequest);
        }),
        on_activate: EventHandler::new(move |_| {
            let _ = send(&FileDirectoryActivateRequest);
        }),
        on_parent: EventHandler::new(move |_| {
            let _ = send(&FileDirectoryParentRequest);
        }),
        on_toggle_hidden: EventHandler::new(move |_| {
            let _ = send(&FileDirectoryToggleHiddenRequest);
        }),
    };
    let git_diff_callbacks = use_hook(|| DiffCallbacks {
        on_reveal: EventHandler::new(move |(generation, revision, start, end)| {
            let _ = send(&DiffRevealRequest {
                generation,
                revision,
                start,
                end,
            });
        }),
        on_hunk: EventHandler::new(move |(repo_root, path, path_bytes, hunk, accept)| {
            let _ = send(&HunkRequest {
                repo_root,
                path,
                path_bytes,
                hunk,
                accept,
            });
        }),
        ..Default::default()
    });
    let gw = usize::from(GutterWidth((ws.vp.total_lines)()));
    let editor_tabs = ws
        .open_editors
        .read()
        .as_ref()
        .map(|event| event.items.clone())
        .unwrap_or_default();
    let breadcrumb_caret_line =
        match (ws.doc.file_view_mode)() == FileViewMode::Note && (ws.doc.is_markdown)() {
            true => (ws.cn.source_cursor)().line,
            false => (ws.cn.cursor)().line,
        };
    let measure_text = vec!["X".repeat(MEASURE_COLS); MEASURE_ROWS].join("\n");
    let measure_wide_text = MEASURE_WIDE_GLYPH.repeat(MEASURE_COLS);
    let panel_state = (ws.panel)();
    let panel_selection = panel_state.selected as usize;
    let (references, comp_filtered, comp_anchor) = match panel_state.content {
        Some(FilePanelContent::References { items }) => (items, Vec::new(), (0, 0)),
        Some(FilePanelContent::Completion {
            items,
            replace_from_col,
            line,
        }) => (Vec::new(), items, (line, replace_from_col)),
        None => (Vec::new(), Vec::new(), (0, 0)),
    };
    let refs_open = !references.is_empty();
    let comp_open = !comp_filtered.is_empty();
    let comp_sel_clamped = panel_selection.min(comp_filtered.len().saturating_sub(1));

    rsx! {
        if !(ws.doc.doc_title)().is_empty() {
            document::Title { "{ws.doc.doc_title}" }
        }
        if !(ws.doc.git_path)().is_empty() {
            document::Link { rel: "icon", href: String::from(FileIcon::from((FilePath(&(ws.doc.git_path)()), (ws.doc.mode)() == Mode::Dir))) }
        }
        div {
            id: PAGE_ID,
            class: "relative flex h-full w-full flex-col overflow-hidden bg-background",
            onmouseup: move |_| {
                note_dragging.set(false);
                editor_dragging.set(false);
                editor_drag_origin.set(None);
            },

            PaneWidth {}

            div {
                class: "flex min-h-0 flex-1 flex-row overflow-hidden",

                if (ws.doc.mode)() != Mode::Dir || (ws.sidebar_view)() == SidebarView::Search {
                    ExplorerSidebar {
                        pane: ws.explorer,
                        caret_line: (ws.outline_navigation.line)().unwrap_or(breadcrumb_caret_line),
                        view: ws.sidebar_view,
                    }
                }

                div {
                    id: EditorFocus::CONTAINER_ID,
                    tabindex: "0",
                    class: "relative flex h-full min-w-0 flex-1 flex-col overflow-hidden bg-background text-foreground font-mono text-sm leading-normal outline-none",
                    style: format!(
                        "--iw:{};{}{}",
                        (ws.doc.indent)().width,
                        String::from((ws.vp.cell_dims)()),
                        ws.doc.theme_style
                    ),

                    onmousedown: move |e: Event<MouseData>| {
                        match (ws.doc.mode)() {
                            Mode::Text => {
                                if !(ws.doc.reading_note)() || (ws.cn.note_cursor.editing)() {
                                    e.prevent_default();
                                }
                                if (ws.doc.file_view_mode)() == FileViewMode::Note && (ws.doc.is_markdown)() {
                                    if (ws.cn.note_cursor.editing)() {
                                        () = <()>::from(FocusClaim::from(EditorFocus::FILE));
                                    } else {
                                        () = <()>::from(FocusClaim::from(EditorFocus::CONTAINER));
                                    }
                                } else {
                                    () = <()>::from(FocusClaim::from(EditorFocus::FILE));
                                }
                            }
                            Mode::Dir => {}
                            Mode::Media(_) => <()>::from(FocusClaim::from(EditorFocus::CONTAINER)),
                        }
                    },

                    onkeydown: move |e: Event<KeyboardData>| {
                        let current_mode = (ws.doc.mode)();
                        if current_mode == Mode::Dir {
                            let modifiers = e.modifiers();
                            if !(modifiers.ctrl() || modifiers.meta() || modifiers.alt()) {
                                let handler = match e.key().to_string().as_str() {
                                    "j" | "ArrowDown" => Some(directory_keys.on_next),
                                    "k" | "ArrowUp" => Some(directory_keys.on_previous),
                                    "l" | "ArrowRight" | "Enter" => Some(directory_keys.on_activate),
                                    "h" | "ArrowLeft" => Some(directory_keys.on_parent),
                                    "." => Some(directory_keys.on_toggle_hidden),
                                    _ => None,
                                };
                                if let Some(handler) = handler {
                                    e.prevent_default();
                                    e.stop_propagation();
                                    handler.call(());
                                    return;
                                }
                            }
                        }
                        if current_mode != Mode::Dir && {
                            let _ = KeyClaimed::from((&ws.keys.claim, &e, |_| false));
                            !e.default_action_enabled()
                        } {
                            return;
                        }
                        let key = e.key().to_string();
                        if current_mode == Mode::Text
                            && (ws.doc.file_view_mode)() == FileViewMode::Note
                            && (ws.doc.is_markdown)()
                            && !(ws.cn.note_cursor.editing)()
                        {
                            let _ = bool::from(EditorInput(document_revision, &e, (ws.cn.ed_mode)()));
                            return;
                        }
                        let mods = e.modifiers();
                        let plain_key = !e.data().is_composing()
                            && !mods.meta()
                            && !mods.ctrl()
                            && !mods.alt();
                        match current_mode {
                            Mode::Dir => match key.as_str() {
                                "Escape" if plain_key => {
                                    e.prevent_default();
                                    let _ = send(&ExplorerCloseEditor { path: (ws.doc.git_path)() });
                                }
                                " " if plain_key => {
                                    e.prevent_default();
                                    let _ = bool::from(HostEffect::from(MediaElement {
                                        element_id: "preview-video".into(),
                                    }));
                                }
                                _ => {
                                    let _ = KeyClaimed::from((&ws.keys.claim, &e, |_| false));
                                }
                            },
                            _ => {
                                if plain_key && matches!(key.as_str(), "Escape" | "h") {
                                    e.prevent_default();
                                    let _ = send(&FileDirectoryBackRequest);
                                }
                            }
                        }
                    },

                    span {
                        id: MEASURE_ID,
                        class: "invisible absolute left-0 top-0 whitespace-pre [font:inherit]",
                        onresize: move |event: Event<ResizeData>| {
                            let Ok(size) = event.get_border_box_size() else {
                                return;
                            };
                            let measured = CellMetrics {
                                narrow: size.width / MEASURE_COLS as f64,
                                wide: cell_dims.peek().wide,
                                height: size.height / MEASURE_ROWS as f64,
                            };
                            if measured != *cell_dims.peek() {
                                cell_dims.set(measured);
                            }
                        },
                        {measure_text}
                    }

                    span {
                        id: MEASURE_WIDE_ID,
                        class: "invisible absolute left-0 top-0 whitespace-pre [font:inherit]",
                        onresize: move |event: Event<ResizeData>| {
                            let Ok(size) = event.get_border_box_size() else {
                                return;
                            };
                            let measured = CellMetrics {
                                wide: size.width / MEASURE_COLS as f64,
                                ..*cell_dims.peek()
                            };
                            if measured != *cell_dims.peek() {
                                cell_dims.set(measured);
                            }
                        },
                        {measure_wide_text}
                    }

                    EditorHeader {
                        pane: ws.explorer,
                        mode: ws.doc.mode,
                        editor_tabs,
                        find_open: (ws.cn.find_open)(),
                        find_query: (ws.cn.find_query)(),
                        find_forward: (ws.cn.find_forward)(),
                        find_regex: (ws.cn.find_regex)(),
                        keymap: (ws.cn.keymap)(),
                        find_total: (ws.cn.find_total)(),
                        find_index: (ws.cn.find_index)(),
                        is_markdown: (ws.doc.is_markdown)(),
                        is_config: (ws.doc.document_kind)() == FileDocumentKind::Config,
                        git_has_diff: (ws.lg.git_has_diff)(),
                        markdown_has_diff: (ws.doc.markdown_diff)()
                            .as_ref()
                            .is_some_and(|diff| diff.has_changes),
                        kanban_available: (ws.doc.kanban)()
                            .as_ref()
                            .is_some_and(|state| state.available),
                        kanban_board_mode: (ws.doc.kanban)()
                            .as_ref()
                            .is_some_and(|state| state.board_mode),
                        view_mode: (ws.doc.file_view_mode)(),
                        tidy: (ws.tidy)(),
                    }

                    {
                        let msg = ws.doc.error.read().clone();
                        (!msg.is_empty()).then(|| rsx! {
                            div {
                                class: "absolute inset-0 z-50 flex items-center justify-center bg-black/60",
                                div {
                                    class: "flex max-w-xl flex-col items-center gap-3 rounded-md border border-destructive bg-background px-4 py-3 text-sm text-destructive",
                                    span { class: "break-all text-center", "{msg}" }
                                    if (ws.doc.error_undecodable)() {
                                        EncodingRecovery {}
                                    }
                                }
                            }
                        })
                    }

                    if !(ws.doc.error)().is_empty() {
                        div {
                            class: "flex min-h-0 flex-1 flex-col items-center justify-center gap-2 p-8 text-center",
                            div { class: "text-sm font-medium text-foreground", {translate("editor-cannot-open")} }
                            div { class: "max-w-xl break-all font-mono text-xs text-muted-foreground", "{(ws.doc.error)()}" }
                        }
                    }

                    match (ws.doc.mode)() {
                        Mode::Media(kind) => rsx! { WorkspaceMediaPane { kind } },
                        Mode::Dir => rsx! { WorkspaceDirPane {} },
                        Mode::Text => {
                            let md_diff = (ws.doc.markdown_diff)();
                            let show_md_diff = (ws.doc.file_view_mode)() == FileViewMode::Diff
                                && (ws.doc.is_markdown)()
                                && md_diff.as_ref().is_some_and(|diff| diff.has_changes);
                            let show_git_diff = (ws.lg.git_has_diff)() && !show_md_diff;
                            rsx! {
                                if show_md_diff {
                                    if let Some(diff) = md_diff {
                                        MarkdownRevisionDiffView { diff }
                                    }
                                }
                                if show_git_diff {
                                    DiffView {
                                        repo_root: ws.lg.git_repo_root,
                                        path: ws.doc.git_path,
                                        viewport: ws.lg.git_diff_viewport,
                                        display_rows: ws.lg.git_diff_rows,
                                        loading: (ws.lg.git_state)().diff_loading,
                                        visible: (ws.doc.file_view_mode)() == FileViewMode::Diff,
                                        callbacks: Some(git_diff_callbacks),
                                    }
                                }
                                if (ws.doc.file_view_mode)() == FileViewMode::Note && (ws.doc.is_markdown)() {
                                    WorkspaceNotePane {
                                        document_revision,
                                        comp_open,
                                        comp_filtered,
                                        comp_sel_clamped,
                                    }
                                } else if (ws.doc.file_view_mode)() == FileViewMode::Form
                                    && (ws.doc.document_kind)() == FileDocumentKind::Config
                                {
                                    WorkspaceConfigPane { document_revision }
                                } else if !show_md_diff
                                    && ((ws.doc.file_view_mode)() != FileViewMode::Diff || !(ws.lg.git_has_diff)())
                                {
                                    WorkspaceTextPane {
                                        document_revision,
                                        gw,
                                        comp_open,
                                        comp_filtered,
                                        comp_anchor,
                                        comp_sel_clamped,
                                    }
                                }
                            }
                        }
                    }

                    WorkspaceNotices {}
                    EditorContextMenu { position: ws.lg.ctx_menu, offered: ws.lg.lsp_capabilities }
                    ReferencesPanel {
                        open: refs_open,
                        items: references,
                        selected: panel_selection,
                    }
                }
            }

            WorkspaceFooter {}
        }
    }
}

const PAGE_ID: &str = "file-page";
const MEASURE_ID: &str = "file-measure";
const MEASURE_WIDE_ID: &str = "file-measure-wide";
const MEASURE_COLS: usize = 80;
const MEASURE_ROWS: usize = 8;
const MEASURE_WIDE_GLYPH: &str = "\u{6f22}";
pub(crate) const HOVER_DELAY_MS: u32 = 300;
pub(crate) const SCROLL_ID: &str = "file-scroll";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Dir,
    Text,
    Media(MediaKind),
}

#[derive(Clone, Copy)]
struct ToggleButtonClass(bool);

impl From<ToggleButtonClass> for &'static str {
    fn from(ToggleButtonClass(active): ToggleButtonClass) -> Self {
        if active {
            "rounded-md bg-foreground/[0.07] px-2 py-1 text-foreground transition-colors duration-150"
        } else {
            "rounded-md px-2 py-1 text-foreground/45 transition-colors duration-150 hover:bg-foreground/[0.035] hover:text-foreground"
        }
    }
}

#[derive(Clone, Copy)]
struct PointerDrag {
    origin: (i32, i32),
    current: (i32, i32),
}

impl From<PointerDrag> for bool {
    fn from(drag: PointerDrag) -> Self {
        let dx = f64::from(drag.current.0) - f64::from(drag.origin.0);
        let dy = f64::from(drag.current.1) - f64::from(drag.origin.1);
        dx * dx + dy * dy >= 16.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NoteCursorActivation {
    Center(u32),
    PreserveViewport(u32),
}

impl TryFrom<(Option<u32>, bool, u32)> for NoteCursorActivation {
    type Error = ();

    fn try_from(
        (reveal_line, restore_vim_cursor, cursor_line): (Option<u32>, bool, u32),
    ) -> Result<Self, Self::Error> {
        reveal_line
            .map(Self::Center)
            .or_else(|| restore_vim_cursor.then_some(Self::PreserveViewport(cursor_line)))
            .ok_or(())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use dioxus::core::{Mutation, VirtualDom};
    use dioxus::html::{
        EventData, Location, Modifiers, SerializedHtmlEventConverter, SerializedKeyboardData,
        set_event_converter,
    };

    use super::*;

    #[component]
    fn DirectoryKeyContainer(requests: Rc<RefCell<Vec<&'static str>>>) -> Element {
        let next = Rc::clone(&requests);
        let previous = Rc::clone(&requests);
        let activate = Rc::clone(&requests);
        let parent = Rc::clone(&requests);
        let hidden = Rc::clone(&requests);
        let keys = DirectoryKeys {
            on_next: EventHandler::new(move |_| next.borrow_mut().push("next")),
            on_previous: EventHandler::new(move |_| previous.borrow_mut().push("previous")),
            on_activate: EventHandler::new(move |_| activate.borrow_mut().push("activate")),
            on_parent: EventHandler::new(move |_| parent.borrow_mut().push("parent")),
            on_toggle_hidden: EventHandler::new(move |_| hidden.borrow_mut().push("hidden")),
        };
        rsx! { div { onkeydown: move |event: KeyboardEvent| {
            let modifiers = event.modifiers();
            if !(modifiers.ctrl() || modifiers.meta() || modifiers.alt()) {
                let handler = match event.key().to_string().as_str() {
                    "j" | "ArrowDown" => Some(keys.on_next),
                    "k" | "ArrowUp" => Some(keys.on_previous),
                    "l" | "ArrowRight" | "Enter" => Some(keys.on_activate),
                    "h" | "ArrowLeft" => Some(keys.on_parent),
                    "." => Some(keys.on_toggle_hidden),
                    _ => None,
                };
                if let Some(handler) = handler {
                    event.prevent_default();
                    event.stop_propagation();
                    handler.call(());
                }
            }
        } } }
    }

    #[test]
    fn directory_keys_work_on_the_outer_container_and_preserve_command_shortcuts() {
        set_event_converter(Box::new(SerializedHtmlEventConverter));
        let requests = Rc::new(RefCell::new(Vec::new()));
        let mut dom = VirtualDom::new_with_props(
            DirectoryKeyContainer,
            DirectoryKeyContainerProps {
                requests: Rc::clone(&requests),
            },
        );
        let rendered = dom.rebuild_to_vec();
        let container = rendered
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::NewEventListener { name, id } if name == "keydown" => Some(*id),
                _ => None,
            })
            .unwrap();
        for key in [
            Key::ArrowDown,
            Key::ArrowUp,
            Key::ArrowRight,
            Key::ArrowLeft,
            Key::Character("j".to_string()),
            Key::Character("k".to_string()),
            Key::Character("l".to_string()),
            Key::Character("h".to_string()),
            Key::Character(".".to_string()),
        ] {
            let data = EventData::Keyboard(SerializedKeyboardData::new(
                key,
                Code::Unidentified,
                Location::Standard,
                false,
                Modifiers::empty(),
                false,
            ));
            dom.runtime()
                .handle_event("keydown", Event::new(data.into_any(), true), container);
        }
        assert_eq!(
            *requests.borrow(),
            [
                "next", "previous", "activate", "parent", "next", "previous", "activate", "parent",
                "hidden"
            ]
        );
        let data = EventData::Keyboard(SerializedKeyboardData::new(
            Key::ArrowLeft,
            Code::ArrowLeft,
            Location::Standard,
            false,
            Modifiers::META,
            false,
        ));
        dom.runtime()
            .handle_event("keydown", Event::new(data.into_any(), true), container);
        assert_eq!(requests.borrow().len(), 9);
    }

    #[test]
    fn drag_requires_deliberate_pointer_movement() {
        assert!(!bool::from(PointerDrag {
            origin: (100, 100),
            current: (103, 102),
        }));
        assert!(bool::from(PointerDrag {
            origin: (100, 100),
            current: (104, 100),
        }));
        assert!(bool::from(PointerDrag {
            origin: (100, 100),
            current: (96, 96),
        }));
    }

    #[test]
    fn cursor_restore_preserves_viewport_until_explicit_reveal() {
        assert_eq!(
            NoteCursorActivation::try_from((Some(12), true, 8)).ok(),
            Some(NoteCursorActivation::Center(12))
        );
        assert_eq!(
            NoteCursorActivation::try_from((None, true, 8)).ok(),
            Some(NoteCursorActivation::PreserveViewport(8))
        );
        assert_eq!(NoteCursorActivation::try_from((None, false, 8)).ok(), None);
    }
}

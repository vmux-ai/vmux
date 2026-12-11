use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use vmux_api::annotation::{AnnotationAnchor, AnnotationDraftOpenRequest, VisualRegion};
use vmux_api::editor::KeymapKind;
use vmux_api::media::MediaKind;
use vmux_ecs::event::*;
use vmux_git::ui::GitFooter;
use vmux_ui::components::page::PageToolbarRow;
use vmux_ui::directory::DirectoryNavigator;
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView};

use super::Mode;
use super::model::WorkspaceState;
use crate::ui::address::EditorAddress;
use crate::ui::diagnostic::DiagnosticPresentation;
use crate::ui::directory::PreviewPane;
use crate::ui::kanban::KnowledgeKanbanPane;
use crate::ui::pdf::PdfViewerPane;
use crate::ui::sidebar::{ExplorerPane, ExplorerToggleButton};
use crate::ui::status::{FileStatusInfo, FileStatusScope};
use crate::ui::toolbar::{EditorTabStrip, FindBar, VimStatus};

#[component]
pub(super) fn EditorHeader(
    pane: ExplorerPane,
    mode: Memo<Mode>,
    editor_tabs: Vec<OpenEditorItem>,
    find_open: bool,
    find_query: String,
    find_forward: bool,
    find_regex: bool,
    keymap: KeymapKind,
    find_total: u32,
    find_index: u32,
    is_markdown: bool,
    git_has_diff: bool,
    markdown_has_diff: bool,
    kanban_available: bool,
    kanban_board_mode: bool,
    view_mode: FileViewMode,
    tidy: Option<FileTidyState>,
) -> Element {
    let has_diff = git_has_diff || markdown_has_diff;
    rsx! {
        PageToolbarRow {
            class: "min-h-8 h-auto flex-wrap gap-1.5 px-2 py-0.5 sm:h-8 sm:flex-nowrap sm:gap-2 sm:px-3 sm:py-0".to_string(),
            if mode() != Mode::Dir {
                ExplorerToggleButton { pane, mode }
            }
            EditorTabStrip { tabs: editor_tabs }
            EditorAddress { show_search: mode() == Mode::Dir }
            if mode() == Mode::Dir && kanban_available {
                DirectoryBoardToggle { board_mode: kanban_board_mode }
            }
            if find_open {
                FindBar {
                    query: find_query,
                    forward: find_forward,
                    regex: find_regex,
                    vim: keymap == KeymapKind::Vim,
                    total: find_total,
                    index: find_index,
                }
            }
            if mode() == Mode::Text && (is_markdown || has_diff) {
                EditorViewModeToggle { is_markdown, git_has_diff: has_diff, view_mode }
            }
            if mode() == Mode::Text {
                EditorAnnotateButton {}
                EditorKeymapToggle { keymap }
            }
            if let Some(count) = tidy.and_then(|state| state.count) {
                EditorTidyBanner { count }
            }
        }
    }
}

#[component]
fn DirectoryBoardToggle(board_mode: bool) -> Element {
    rsx! {
        div { class: "flex shrink-0 items-center gap-0.5 text-[10px] font-medium",
            button {
                r#type: "button",
                class: Mode::button_class(!board_mode),
                onclick: move |_| {
                    let _ = send(&vmux_api::knowledge::KnowledgeBoardToggleRequest { board_mode: false });
                },
                {translate("knowledge-kanban-files")}
            }
            button {
                r#type: "button",
                class: Mode::button_class(board_mode),
                onclick: move |_| {
                    let _ = send(&vmux_api::knowledge::KnowledgeBoardToggleRequest { board_mode: true });
                },
                {translate("knowledge-kanban-board")}
            }
        }
    }
}

#[component]
fn EditorViewModeToggle(is_markdown: bool, git_has_diff: bool, view_mode: FileViewMode) -> Element {
    rsx! {
        div { class: "flex shrink-0 items-center gap-0.5 text-[10px] font-medium",
            if is_markdown {
                button {
                    class: Mode::button_class(view_mode == FileViewMode::Note),
                    title: translate("editor-rendered-markdown"),
                    onclick: move |_| {
                        let _ = send(&FileViewModeSet { mode: FileViewMode::Note });
                    },
                    {translate("editor-note")}
                }
            }
            button {
                class: Mode::button_class(
                    view_mode == FileViewMode::Editor
                        || (view_mode == FileViewMode::Note && !is_markdown),
                ),
                title: translate("editor-source-editor"),
                onclick: move |_| {
                    let _ = send(&FileViewModeSet { mode: FileViewMode::Editor });
                },
                {translate("editor-editor")}
            }
            if git_has_diff {
                button {
                    class: Mode::button_class(view_mode == FileViewMode::Diff),
                    title: translate("editor-git-diff"),
                    onclick: move |_| {
                        let _ = send(&FileViewModeSet { mode: FileViewMode::Diff });
                    },
                    {translate("editor-diff")}
                }
            }
        }
    }
}

#[component]
fn EditorAnnotateButton() -> Element {
    let ws = use_context::<WorkspaceState>();
    rsx! {
        button {
            r#type: "button",
            class: "flex h-6 shrink-0 cursor-pointer items-center gap-1 rounded px-1.5 text-[10px] font-medium text-muted-foreground transition-colors hover:bg-foreground/[0.06] hover:text-foreground",
            title: translate("annotate-pick-page"),
            onclick: move |_| {
                let file_path = (ws.doc.path)();
                let line = (ws.cn.cursor)().line + 1;
                let _ = send(&AnnotationDraftOpenRequest {
                    anchor: AnnotationAnchor::CodeRange {
                        file_path,
                        start_line: line,
                        end_line: line,
                        symbol: None,
                        code_excerpt: String::new(),
                    },
                });
            },
            LineIconView { icon: LineIcon::Pencil, class: "size-3".to_string() }
        }
    }
}

#[component]
fn EditorKeymapToggle(keymap: KeymapKind) -> Element {
    rsx! {
        div {
            class: "flex shrink-0 items-center gap-0.5 text-[10px] font-medium",
            title: translate("schema-keymap"),
            button {
                class: Mode::button_class(keymap == KeymapKind::Vscode),
                onclick: move |_| {
                    let _ = send(&FileKeymapSet { keymap: KeymapKind::Vscode });
                },
                {translate("editor-keymap-standard")}
            }
            button {
                class: Mode::button_class(keymap == KeymapKind::Vim),
                onclick: move |_| {
                    let _ = send(&FileKeymapSet { keymap: KeymapKind::Vim });
                },
                {translate("editor-keymap-vim")}
            }
        }
    }
}

#[component]
fn EditorTidyBanner(count: u32) -> Element {
    rsx! {
        div {
            class: "flex shrink-0 items-center gap-1.5 text-[11px]",
            span {
                class: "select-none text-primary",
                {translate_with(
                    "editor-unchanged-previews",
                    &[("count", TranslationValue::Number(count as i64))],
                )}
            }
            button {
                class: "rounded-full bg-primary/20 px-2 py-0.5 font-medium text-primary hover:bg-primary/30",
                onclick: move |_| {
                    let _ = send(&FileTidyRequest { choice: TidyChoice::Tidy });
                },
                {translate("editor-tidy")}
            }
            button {
                class: "rounded-full px-2 py-0.5 text-foreground/60 hover:bg-foreground/10",
                onclick: move |_| {
                    let _ = send(&FileTidyRequest { choice: TidyChoice::Always });
                },
                {translate("editor-always")}
            }
            button {
                class: "rounded-full px-1.5 py-0.5 text-foreground/40 hover:bg-foreground/10",
                onclick: move |_| {
                    let _ = send(&FileTidyRequest { choice: TidyChoice::Dismiss });
                },
                "\u{2715}"
            }
        }
    }
}

#[component]
pub(super) fn EditorLoadingSkeleton() -> Element {
    rsx! {
        div { aria_busy: true, class: "flex flex-col gap-2 px-4 py-3", "data-vmux-loading-surface": "",
            for width in ["w-8/12", "w-6/12", "w-10/12", "w-7/12", "w-9/12"] {
                vmux_ui::components::skeleton::Skeleton { class: "h-3 {width} bg-foreground/[0.05]" }
            }
        }
    }
}

#[component]
pub(super) fn WorkspaceMediaPane(kind: MediaKind) -> Element {
    let ws = use_context::<WorkspaceState>();
    let img_dims = use_hook(|| Rc::new(Cell::new((800.0_f64, 600.0_f64))));
    let img_resize = Rc::clone(&img_dims);
    let img_click = Rc::clone(&img_dims);
    rsx! {
        div { class: "flex min-h-0 flex-1 items-center justify-center overflow-auto p-4",
            if let Some(m) = (ws.doc.media)() {
                match kind {
                    MediaKind::Image => rsx! {
                        div {
                            class: "relative inline-block max-h-full max-w-full",
                            onresize: move |event: ResizeEvent| {
                                if let Ok(size) = event.get_content_box_size()
                                    && size.width > 1.0
                                    && size.height > 1.0
                                {
                                    img_resize.set((size.width, size.height));
                                }
                            },
                            onclick: move |event: MouseEvent| {
                                if !event.modifiers().alt() {
                                    return;
                                }
                                let coords = event.element_coordinates();
                                let (w, h) = img_click.get();
                                let x_bp = ((coords.x / w.max(1.0)).clamp(0.0, 1.0) * 10_000.0).round() as u16;
                                let y_bp = ((coords.y / h.max(1.0)).clamp(0.0, 1.0) * 10_000.0).round() as u16;
                                let _ = send(&AnnotationDraftOpenRequest {
                                    anchor: AnnotationAnchor::ImageRegion {
                                        file_path: (ws.doc.path)(),
                                        image_width: w.round() as u32,
                                        image_height: h.round() as u32,
                                        region: VisualRegion {
                                            x_bp,
                                            y_bp,
                                            width_bp: 0,
                                            height_bp: 0,
                                            crop_path: None,
                                            context_path: None,
                                        },
                                    },
                                });
                            },
                            img { src: "{m.url}", class: "max-h-full max-w-full rounded-xl object-contain shadow-[0_0_30px_-8px_color-mix(in_oklab,var(--primary)_40%,transparent)] ring-1 ring-primary/20" }
                        }
                    },
                    MediaKind::Video => rsx! {
                        video {
                            src: "{m.url}",
                            controls: true,
                            autoplay: false,
                            class: "max-h-full max-w-full rounded-xl shadow-[0_0_30px_-8px_color-mix(in_oklab,var(--primary)_40%,transparent)] ring-1 ring-primary/20",
                        }
                    },
                    MediaKind::Audio => rsx! {
                        audio { src: "{m.url}", controls: true, class: "w-2/3" }
                    },
                    MediaKind::Pdf => {
                        let display = (ws.doc.path)();
                        rsx! {
                            PdfViewerPane {
                                media: m.clone(),
                                display_path: display,
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn WorkspaceDirPane() -> Element {
    let ws = use_context::<WorkspaceState>();
    if let Some(kanban) = (ws.doc.kanban)()
        && kanban.available
        && kanban.board_mode
    {
        return rsx! { KnowledgeKanbanPane { state: kanban } };
    }
    let preview = (ws.doc.preview)();
    rsx! {
        DirectoryNavigator {
            path: (ws.doc.path)(),
            parent_entries: (ws.doc.parent_entries)(),
            entries: (ws.doc.dir_entries)(),
            children: match preview.as_ref().map(|preview| &preview.kind) {
                Some(PreviewKind::Dir(entries)) => Some(entries.clone()),
                _ => None,
            },
            selected: (ws.doc.selected)(),
            thumbs: (ws.doc.thumbs)(),
            preview: rsx! { PreviewPane { preview } },
            on_select: move |(index, _)| {
                let Ok(index) = u32::try_from(index) else {
                    return;
                };
                let _ = send(&FileDirectorySelectRequest { index });
            },
            on_ascend: move |target| {
                let _ = send(&FileDirectoryAscendRequest { target });
            },
            on_descend: move |target| {
                let _ = send(&FileDirectoryDescendRequest { target });
            },
            on_open: move |entry: FileDirEntry| {
                let _ = send(&FileDirectoryOpenRequest { path: entry.path });
            },
            on_next: move |_| {
                let _ = send(&FileDirectoryNextRequest);
            },
            on_previous: move |_| {
                let _ = send(&FileDirectoryPreviousRequest);
            },
            on_activate: move |_| {
                let _ = send(&FileDirectoryActivateRequest);
            },
            on_parent: move |_| {
                let _ = send(&FileDirectoryParentRequest);
            },
            on_toggle_hidden: move |_| {
                let _ = send(&FileDirectoryToggleHiddenRequest);
            },
        }
    }
}

#[component]
pub(super) fn WorkspaceNotices() -> Element {
    let ws = use_context::<WorkspaceState>();
    rsx! {
        {
            (ws.lg.lsp_install_notice)()
                .and_then(|notice| notice.progress.map(|progress| (progress, notice.installed)))
                .map(|(progress, installed)| {
                let (icon_class, icon, spinning) = match progress.phase {
                    InstallPhase::Done => ("text-success", "✓", false),
                    InstallPhase::Failed => ("text-destructive", "×", false),
                    _ => ("text-primary", "", true),
                };
                let message = if installed {
                    translate("lsp-status-installed")
                } else {
                    progress.message.clone()
                };
                let detail = progress
                    .pct
                    .map_or_else(|| message.clone(), |percent| format!("{message} {percent}%"));
                rsx! {
                    div {
                        class: "pointer-events-none fixed right-4 bottom-14 z-[60] flex w-[min(20rem,calc(100vw-2rem))] items-center gap-3 rounded-xl bg-background/95 px-3 py-2.5 text-xs text-foreground shadow-[0_12px_40px_rgba(0,0,0,0.28)] ring-1 ring-inset ring-foreground/10 backdrop-blur-xl",
                        if spinning {
                            span { class: "h-4 w-4 shrink-0 animate-spin rounded-full border-2 border-primary/25 border-t-primary" }
                        } else {
                            span { class: "grid h-4 w-4 shrink-0 place-items-center text-base font-semibold {icon_class}", "{icon}" }
                        }
                        div { class: "min-w-0",
                            div { class: "truncate font-medium", "{progress.name}" }
                            div { class: "truncate text-[10px] text-muted-foreground", "{detail}" }
                        }
                    }
                }
            })
        }
        {
            (ws.doc.edit_notice)()
                .and_then(|notice| notice.reason)
                .map(|reason| {
                rsx! {
                    div {
                        class: "pointer-events-none fixed right-4 bottom-14 z-[60] flex w-[min(20rem,calc(100vw-2rem))] items-center gap-3 rounded-xl bg-background/95 px-3 py-2.5 text-xs text-foreground shadow-[0_12px_40px_rgba(0,0,0,0.28)] ring-1 ring-inset ring-foreground/10 backdrop-blur-xl",
                        span { class: "grid h-4 w-4 shrink-0 place-items-center text-base font-semibold text-destructive", "×" }
                        div { class: "min-w-0",
                            div { class: "truncate font-medium", {translate("editor-edit-failed")} }
                            div { class: "truncate text-[10px] text-muted-foreground", "{reason}" }
                        }
                    }
                }
            })
        }
        {
            (ws.lg.hover_diag)().map(|d| rsx! {
                div {
                    class: "pointer-events-none absolute right-4 bottom-5 z-50 max-w-[min(28rem,calc(100vw-2rem))] rounded-xl bg-foreground/[0.04] px-3 py-2 text-xs text-foreground/90 ring-1 ring-inset ring-foreground/10 backdrop-blur-2xl shadow-lg dark:shadow-[0_8px_40px_-12px_rgba(0,0,0,0.7)]",
                    div { class: "flex items-center gap-2",
                        span { class: "{DiagnosticPresentation(d.severity).color_class()}", "●" }
                        span { class: "whitespace-pre-wrap", "{d.message}" }
                    }
                    if let Some(src) = d.source.as_ref() {
                        div { class: "mt-1 opacity-50", "{src}" }
                    }
                }
            })
        }
    }
}

#[component]
pub(super) fn WorkspaceFooter() -> Element {
    let ws = use_context::<WorkspaceState>();
    let status_scope = FileStatusScope::new(
        (ws.doc.mode)(),
        (ws.doc.file_view_mode)(),
        (ws.doc.is_markdown)(),
        (ws.lg.git_has_diff)(),
    );
    let status_caret = match status_scope.reading_note() {
        true => (ws.cn.source_cursor)(),
        false => (ws.cn.cursor)(),
    };
    rsx! {
        GitFooter {
            git_state: ws.lg.git_state,
            always_visible: status_scope.shows_anything(),
            leading: rsx! {
                if (ws.doc.mode)() == Mode::Text && (ws.cn.keymap)() == KeymapKind::Vim {
                    VimStatus { label: (ws.cn.ed_label)() }
                }
            },
            if !status_scope.reading_note() {
                {
                    (ws.lg.lsp_status)().and_then(|s| (s.state != LspServerState::Ready).then_some(s)).map(|s| {
                        let (dot, label) = match s.state {
                            LspServerState::Ready => unreachable!(),
                            LspServerState::Starting => (
                                "text-warning",
                                translate_with(
                                    "editor-lsp-starting",
                                    &[("server", TranslationValue::String(&s.server))],
                                ),
                            ),
                            LspServerState::Missing => (
                                "text-destructive",
                                translate_with(
                                    "editor-lsp-not-installed",
                                    &[("server", TranslationValue::String(&s.server))],
                                ),
                            ),
                        };
                        rsx! {
                            span {
                                class: "flex shrink-0 items-center gap-1.5",
                                title: "LSP",
                                span { class: "{dot}", "\u{25CF}" }
                                span { "{label}" }
                            }
                        }
                    })
                }
            }
            if status_scope.shows_anything() {
                FileStatusInfo {
                    scope: status_scope,
                    line: status_caret.line + 1,
                    col: status_caret.char_col + 1,
                    indent: (ws.doc.indent)(),
                    line_ending: (ws.doc.line_ending)(),
                    encoding: (ws.doc.encoding)(),
                    language: (ws.doc.language)(),
                }
            }
        }
    }
}

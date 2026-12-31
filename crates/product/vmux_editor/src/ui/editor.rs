use crate::event::DocumentPointerInput;
use std::collections::HashMap;

use dioxus::html::input_data::MouseButton;
use dioxus::prelude::component;
use dioxus::prelude::*;
use vmux_contract::event::{
    DiagSeverity, FileDefinitionRequest, FileDiagnostic, FileFoldToggle, FileHoverDismissRequest,
    FileHoverRequest, FileLine, FileLineLayout, FoldGutter,
};
use vmux_git::event::GitLineStatus;
use vmux_ui::diff::DiffTone;
use vmux_ui::focus::FocusClaim;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};
use vmux_ui::platform::Platform;

use super::diagnostic::DiagnosticPresentation;
use super::state::{FileUi, FileUiRevision};
use super::text_geometry::{CellMetrics, CharColumnX, GutterWidth, PointerColumn};
use super::text_style::{GitLineTone, StyledSpanStyle};
use super::{EditorFocus, HOVER_DELAY_MS};

#[component]
pub(super) fn EditorLines(
    lines: ReadSignal<Vec<FileLine>>,
    line_layouts: ReadSignal<Vec<FileLineLayout>>,
    first_row: ReadSignal<u32>,
    diagnostics: ReadSignal<Vec<FileDiagnostic>>,
    git_line_markers: ReadSignal<HashMap<u32, GitLineStatus>>,
    wrap_columns: ReadSignal<u16>,
    cell_height: f64,
    gutter_chars: usize,
    total_lines: ReadSignal<u32>,
    cell_dims: Signal<CellMetrics>,
    ctx_menu: Signal<Option<(f64, f64, u32, u32)>>,
    editor_dragging: Signal<bool>,
    editor_drag_origin: Signal<Option<(i32, i32)>>,
    gutter_hover: Signal<bool>,
    hover_pos: Signal<Option<(u32, u32)>>,
    hover_diag: Signal<Option<FileDiagnostic>>,
) -> Element {
    let current_lines = lines();
    let layouts = line_layouts();
    let start_row = first_row();
    let mut chunks: Vec<LineChunk> = Vec::new();
    for (i, line) in current_lines.iter().enumerate() {
        let found = layouts.binary_search_by_key(&line.line_no, |layout| layout.line_no);
        let layout = match found {
            Ok(at) => layouts[at],
            Err(_) => FileLineLayout {
                line_no: line.line_no,
                row: start_row + i as u32,
                rows: 1,
            },
        };
        let start = line.line_no - (line.line_no % LineChunk::LINES);
        if chunks.last().is_none_or(|chunk| chunk.start != start) {
            chunks.push(LineChunk {
                start,
                rows: Vec::new(),
            });
        }
        if let Some(chunk) = chunks.last_mut() {
            chunk.rows.push((line.clone(), layout));
        }
    }
    let diags = diagnostics();
    let markers = git_line_markers();
    let wrap_cols = wrap_columns();
    rsx! {
        for chunk in chunks {
            EditorLineChunk {
                key: "{chunk.start}",
                rows: chunk.rows,
                diagnostics: diags.clone(),
                markers: markers.clone(),
                wrap_cols,
                cell_height,
                gutter_chars,
                total_lines,
                cell_dims,
                ctx_menu,
                editor_dragging,
                editor_drag_origin,
                gutter_hover,
                hover_pos,
                hover_diag,
            }
        }
    }
}

struct LineChunk {
    start: u32,
    rows: Vec<(FileLine, FileLineLayout)>,
}

impl LineChunk {
    const LINES: u32 = 24;
}

#[component]
fn EditorLineChunk(
    rows: Vec<(FileLine, FileLineLayout)>,
    diagnostics: Vec<FileDiagnostic>,
    markers: HashMap<u32, GitLineStatus>,
    wrap_cols: u16,
    cell_height: f64,
    gutter_chars: usize,
    total_lines: ReadSignal<u32>,
    cell_dims: Signal<CellMetrics>,
    ctx_menu: Signal<Option<(f64, f64, u32, u32)>>,
    editor_dragging: Signal<bool>,
    editor_drag_origin: Signal<Option<(i32, i32)>>,
    gutter_hover: Signal<bool>,
    hover_pos: Signal<Option<(u32, u32)>>,
    hover_diag: Signal<Option<FileDiagnostic>>,
) -> Element {
    rsx! {
        for (line, layout) in rows.iter() {
            {
                let ln = line.line_no;
                let mut line_diags: Vec<FileDiagnostic> = Vec::new();
                for d in diagnostics.iter() {
                    if d.line == ln {
                        line_diags.push(d.clone());
                    }
                }
                rsx! {
                    EditorLineRow {
                        key: "{ln}",
                        line: line.clone(),
                        layout: *layout,
                        severity: DiagnosticPresentation::try_from((diagnostics.as_slice(), ln))
                            .ok()
                            .map(|presentation| presentation.0),
                        diff_marker: markers.get(&(ln + 1)).copied(),
                        diagnostics: line_diags,
                        cell_height,
                        gutter_chars,
                        wrap_cols,
                        total_lines,
                        cell_dims,
                        ctx_menu,
                        editor_dragging,
                        editor_drag_origin,
                        gutter_hover,
                        hover_pos,
                        hover_diag,
                    }
                }
            }
        }
    }
}

#[component]
fn EditorLineRow(
    line: FileLine,
    layout: FileLineLayout,
    severity: Option<DiagSeverity>,
    diff_marker: Option<GitLineStatus>,
    diagnostics: Vec<FileDiagnostic>,
    cell_height: f64,
    gutter_chars: usize,
    wrap_cols: u16,
    total_lines: ReadSignal<u32>,
    cell_dims: Signal<CellMetrics>,
    ctx_menu: Signal<Option<(f64, f64, u32, u32)>>,
    editor_dragging: Signal<bool>,
    editor_drag_origin: Signal<Option<(i32, i32)>>,
    gutter_hover: Signal<bool>,
    hover_pos: Signal<Option<(u32, u32)>>,
    hover_diag: Signal<Option<FileDiagnostic>>,
) -> Element {
    let document_revision = FileUiRevision::from(FileUi::from(())).0;
    let document_revision = document_revision();
    let mut ctx_menu = ctx_menu;
    let mut editor_dragging = editor_dragging;
    let mut editor_drag_origin = editor_drag_origin;
    let mut gutter_hover = gutter_hover;
    let mut hover_pos = hover_pos;
    let mut hover_diag = hover_diag;
    let ln = line.line_no;
    let fold = line.fold;
    let ch = cell_height;
    let gw = gutter_chars;
    let mut line_text = String::new();
    for span in &line.spans {
        line_text.push_str(&span.text);
    }
    let pointer_text = line_text.clone();
    let menu_text = line_text.clone();
    let hover_text = line_text.clone();
    let lt = layout.row as f64 * ch;
    let line_height = layout.rows as f64 * ch;
    let text_class = if wrap_cols > 0 {
        "pointer-events-none relative box-border whitespace-pre-wrap break-all pr-8"
    } else {
        "pointer-events-none relative whitespace-pre pr-8"
    };
    let text_style = if wrap_cols > 0 {
        format!("width:calc(var(--cw) * {wrap_cols} + 2rem);")
    } else {
        String::new()
    };
    let diff_tone = diff_marker.map(|marker| DiffTone::from(GitLineTone(marker)));
    let row_class = match diff_tone {
        Some(tone) => {
            let tint = match tone {
                DiffTone::Added => "bg-success/[0.06] hover:bg-success/[0.10]",
                DiffTone::Modified => "bg-warning/[0.06] hover:bg-warning/[0.10]",
                DiffTone::Deleted => "bg-destructive/[0.06] hover:bg-destructive/[0.10]",
                DiffTone::Staged => "bg-warning/[0.035] hover:bg-warning/[0.07]",
            };
            format!("group absolute inset-x-0 flex items-start {tint}")
        }
        None => "group absolute inset-x-0 flex items-start".to_string(),
    };
    let tone_text_class = diff_tone.map(|tone| match tone {
        DiffTone::Added => "text-success",
        DiffTone::Modified => "text-warning",
        DiffTone::Deleted => "text-destructive",
        DiffTone::Staged => "text-warning/80",
    });
    let line_no_class = match tone_text_class {
        Some(class) => format!("shrink-0 text-right opacity-90 {class}"),
        None => "shrink-0 text-right opacity-40 group-hover:opacity-90".to_string(),
    };
    let sign_class = match tone_text_class {
        Some(class) => format!("ml-1 w-[1ch] shrink-0 text-center font-semibold {class}"),
        None => "ml-1 w-[1ch] shrink-0".to_string(),
    };
    let severity_class = severity.map(|s| <&str>::from(DiagnosticPresentation(s)));
    rsx! {
        div {
            class: "{row_class}",
            style: "top:{lt}px;height:{line_height}px;",
            onpointerdown: move |e: Event<PointerData>| {
                if e.trigger_button() != Some(MouseButton::Primary) {
                    return;
                }
                e.prevent_default();
                ctx_menu.set(None);
                let cell = cell_dims();
                let PointerColumn(_, col) = PointerColumn::from((
                    e.element_coordinates(),
                    usize::from(GutterWidth(total_lines())) as f64 * cell.narrow + 48.0,
                    cell,
                    pointer_text.as_str(),
                    wrap_cols,
                    true,
                ));
                let at = e.client_coordinates();
                editor_dragging.set(false);
                if e.modifiers().meta() {
                    editor_drag_origin.set(None);
                    let _ = send(&FileDefinitionRequest { line: ln, col });
                } else {
                    editor_drag_origin.set(Some((at.x as i32, at.y as i32)));
                    let _ = send(&DocumentPointerInput {
                        revision: document_revision,
                        line: ln,
                        col,
                        extend: e.modifiers().shift(),
                        add: e.modifiers().alt(),
                    });
                }
                () = <()>::from(FocusClaim::from(EditorFocus::FILE));
            },
            oncontextmenu: move |e: Event<MouseData>| {
                e.prevent_default();
                let cell = cell_dims();
                let PointerColumn(_, col) = PointerColumn::from((
                    e.element_coordinates(),
                    usize::from(GutterWidth(total_lines())) as f64 * cell.narrow + 48.0,
                    cell,
                    menu_text.as_str(),
                    wrap_cols,
                    true,
                ));
                let at = e.client_coordinates();
                ctx_menu.set(Some((at.x, at.y, ln, col)));
            },
            onmousemove: move |e: Event<MouseData>| {
                let cell = cell_dims();
                let PointerColumn(x, col) = PointerColumn::from((
                    e.element_coordinates(),
                    usize::from(GutterWidth(total_lines())) as f64 * cell.narrow + 48.0,
                    cell,
                    hover_text.as_str(),
                    wrap_cols,
                    editor_dragging(),
                ));
                if editor_dragging() {
                    e.prevent_default();
                    let _ = send(&DocumentPointerInput {
                        revision: document_revision,
                        line: ln,
                        col,
                        extend: true,
                        add: false,
                    });
                    return;
                }
                let in_gutter = x < 0.0;
                if gutter_hover() != in_gutter {
                    gutter_hover.set(in_gutter);
                }
                if in_gutter {
                    return;
                }
                if hover_pos() != Some((ln, col)) {
                    hover_pos.set(Some((ln, col)));
                    let _ = send(&FileHoverDismissRequest);
                    spawn(async move {
                        Platform::Sleep(HOVER_DELAY_MS).await;
                        if hover_pos() != Some((ln, col)) {
                            return;
                        }
                        let _ = send(&FileHoverRequest { line: ln, col });
                    });
                }
            },
            span {
                class: "sticky left-0 z-[1] relative flex shrink-0 select-none items-center justify-end bg-background pl-4 pr-5 tabular-nums",
                style: "min-width:calc(var(--cw, 1ch) * {gw} + 3rem);height:{ch}px;",
                if let Some(color_class) = severity_class {
                    span { class: "pointer-events-none absolute left-1 {color_class}", "●" }
                }
                span {
                    class: "{line_no_class}",
                    style: "width:calc(var(--cw, 1ch) * {gw});",
                    "{ln + 1}"
                }
                span {
                    class: "{sign_class}",
                    if let Some(tone) = diff_tone {
                        span { title: translate("editor-changed-line"), "{tone.as_ref()}" }
                    }
                }
                match fold {
                    FoldGutter::None => rsx! {},
                    _ => rsx! {
                        FoldMarker {
                            line: ln,
                            collapsed: fold == FoldGutter::Collapsed,
                            revealed: gutter_hover(),
                        }
                    },
                }
            }
            span { class: "{text_class}", style: "{text_style}",
                IndentGuides { levels: line.indent_levels }
                for (i, s) in line.spans.iter().enumerate() {
                    span { key: "{i}", style: "{String::from(StyledSpanStyle(s))}", "{s.text}" }
                }
                for (di, d) in diagnostics.iter().enumerate() {
                    {
                        let color = match d.severity {
                            DiagSeverity::Error => "rgb(239,68,68)",
                            DiagSeverity::Warning => "rgb(245,158,11)",
                            DiagSeverity::Info => "rgb(56,189,248)",
                            DiagSeverity::Hint => "rgb(34,211,238)",
                        };
                        let dc = d.clone();
                        let cell = cell_dims();
                        let left = CharColumnX::from((line_text.as_str(), cell, d.start_col)).0;
                        let width =
                            (CharColumnX::from((line_text.as_str(), cell, d.end_col)).0 - left)
                                .max(1.0);
                        rsx! {
                            span {
                                key: "d{di}",
                                style: format!(
                                    "position:absolute;left:{left}px;width:{width}px;bottom:0;height:1.1em;\
                                     border-bottom:2px solid {color};pointer-events:auto;"
                                ),
                                onmouseenter: move |_| hover_diag.set(Some(dc.clone())),
                                onmouseleave: move |_| hover_diag.set(None),
                            }
                        }
                    }
                }
                if fold == FoldGutter::Collapsed {
                    span { class: "ml-1 rounded bg-white/10 px-1 text-foreground/40", "⋯" }
                }
            }
        }
    }
}

#[component]
pub(super) fn StickyScope(
    lines: Vec<FileLine>,
    cell_height: f64,
    gutter_chars: usize,
    on_pick: EventHandler<u32>,
) -> Element {
    if lines.is_empty() {
        return rsx! {};
    }
    rsx! {
        div { class: "sticky top-0 z-[12] h-0",
            div { class: "absolute inset-x-0 top-0 bg-background/95 backdrop-blur",
                for line in lines {
                    StickyScopeRow {
                        key: "{line.line_no}",
                        line,
                        cell_height,
                        gutter_chars,
                        on_pick,
                    }
                }
            }
        }
    }
}

#[component]
fn StickyScopeRow(
    line: FileLine,
    cell_height: f64,
    gutter_chars: usize,
    on_pick: EventHandler<u32>,
) -> Element {
    let row = line.line_no;
    rsx! {
        div {
            class: "flex cursor-default whitespace-pre hover:bg-foreground/[0.05]",
            style: "height:{cell_height}px;",
            onclick: move |_| on_pick.call(row),
            span {
                class: "sticky left-0 flex shrink-0 select-none items-center justify-end bg-background pl-4 pr-5 tabular-nums text-muted-foreground/60",
                style: "min-width:calc(var(--cw, 1ch) * {gutter_chars} + 3rem);height:{cell_height}px;",
                span {
                    class: "shrink-0 text-right",
                    style: "width:calc(var(--cw, 1ch) * {gutter_chars});",
                    "{row + 1}"
                }
                span { class: "ml-1 w-[1ch] shrink-0" }
            }
            span { class: "pointer-events-none relative whitespace-pre pr-8",
                IndentGuides { levels: line.indent_levels }
                for (i, s) in line.spans.iter().enumerate() {
                    span { key: "{i}", style: "{String::from(StyledSpanStyle(s))}", "{s.text}" }
                }
            }
        }
    }
}

#[component]
fn IndentGuides(levels: u16) -> Element {
    rsx! {
        for level in 0..levels {
            div {
                key: "{level}",
                class: "pointer-events-none absolute inset-y-0 w-px bg-foreground/[0.09]",
                style: "left:calc(var(--cw, 1ch) * var(--iw, 4) * {level});",
            }
        }
    }
}

#[component]
fn FoldMarker(line: u32, collapsed: bool, revealed: bool) -> Element {
    let tone = match collapsed {
        true => "text-foreground/60 opacity-100",
        false if revealed => "text-foreground/35 opacity-100",
        false => "text-foreground/35 opacity-0",
    };
    rsx! {
        span {
            class: "absolute right-0.5 flex h-full w-4 cursor-pointer items-center justify-center transition-opacity hover:!text-foreground {tone}",
            onpointerdown: move |e: Event<PointerData>| {
                e.stop_propagation();
                e.prevent_default();
            },
            onmousedown: move |e: Event<MouseData>| {
                e.stop_propagation();
                e.prevent_default();
                let _ = send(&FileFoldToggle { line });
            },
            LineIconView {
                icon: LineIcon::ChevronDown,
                class: if collapsed { "h-3 w-3 -rotate-90" } else { "h-3 w-3" },
            }
        }
    }
}

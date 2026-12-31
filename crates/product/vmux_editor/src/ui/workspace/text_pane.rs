use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;
use vmux_api::editor::EditMode;
use vmux_contract::event::*;
use vmux_ecs::scroll::EDGE_TRIGGER_K;
use vmux_ui::focus::FocusClaim;
use vmux_ui::hooks::{KeyClaimed, send};
use vmux_ui::ime::{ImeComposition, ImeKeyHandled};

use super::frame::EditorLoadingSkeleton;
use super::model::WorkspaceState;
use super::{PointerDrag, SCROLL_ID};
use crate::event::DocumentTextInput;
use crate::ui::dom::CenterRow;
use crate::ui::editor::{EditorLines, StickyScope};
use crate::ui::input::{EditorFocus, EditorInput};
use crate::ui::menu::{CodeActionMenu, RenameInput};
use crate::ui::text_geometry::{
    CharColumnX, CharRow, LineCharX, RowAdvance, RowRuler, RowSpanWidth, RowX,
};
use crate::ui::text_style::StyledSpanStyle;

#[component]
pub(super) fn WorkspaceTextPane(
    document_revision: u64,
    gw: usize,
    comp_open: bool,
    comp_filtered: Vec<CompletionItem>,
    comp_anchor: (u32, u32),
    comp_sel_clamped: usize,
) -> Element {
    let ws = use_context::<WorkspaceState>();
    let mut hover_pos = ws.lg.hover_pos;
    let mut gutter_hover = ws.vp.gutter_hover;
    let mut editor_dragging = ws.vp.editor_dragging;
    let mut editor_drag_origin = ws.vp.editor_drag_origin;
    let mut last_scroll_req = ws.vp.last_scroll_req;
    let cell = (ws.vp.cell_dims)();
    let (cw, ch) = (cell.narrow, cell.height);
    let overlay_lines = (ws.vp.lines)();
    let overlay_layouts = (ws.vp.line_layouts)();
    let ruler = RowRuler {
        lines: &overlay_lines,
        layouts: &overlay_layouts,
        metrics: cell,
        wrap_columns: (ws.vp.wrap_columns)(),
    };
    let gutter = gw as f64 * cw + 48.0;
    let cur = (ws.cn.cursor)();
    let ed_mode = (ws.cn.ed_mode)();
    let cx = gutter + RowX::from((ruler, cur.row, cur.col)).0;
    let cy = cur.row as f64 * ch;
    let cursor_style = if matches!(ed_mode, EditMode::Insert | EditMode::Replace) {
        format!("left:{cx}px;top:{cy}px;height:{ch}px;width:2px;background:currentColor;")
    } else {
        format!(
            "left:{cx}px;top:{cy}px;height:{ch}px;width:{}px;background:color-mix(in srgb,currentColor 28%,transparent);outline:1px solid currentColor;",
            RowAdvance::from((ruler, cur.row, cur.col)).0.max(2.0)
        )
    };
    let cursor_key = format!("{}:{}:{:?}", cur.row, cur.col, ed_mode);
    let source_ready = bool::from(cell) && ws.vp.viewport_state.read().is_some();
    let spacer = if source_ready {
        (ws.vp.total_rows)() as f64 * ch
    } else {
        160.0
    };
    let ime_active = bool::from(ws.ime);
    let txtcol = match ime_active {
        true => "inherit",
        false => "transparent",
    };
    let field_caret = match ime_active {
        true => "",
        false => "caret-transparent",
    };
    rsx! {
        div {
            id: SCROLL_ID,
            class: "file-mode-editor-enter relative min-h-0 flex-1 overflow-auto",
            onmouseleave: move |_| {
                let _ = send(&FileHoverDismissRequest);
                hover_pos.set(None);
                gutter_hover.set(false);
            },
            onpointermove: move |event: Event<PointerData>| {
                let Some(origin) = editor_drag_origin() else {
                    return;
                };
                let at = event.client_coordinates();
                if !event.held_buttons().contains(MouseButton::Primary) {
                    editor_dragging.set(false);
                    editor_drag_origin.set(None);
                    return;
                }
                if !editor_dragging()
                    && bool::from(PointerDrag {
                        origin,
                        current: (at.x as i32, at.y as i32),
                    })
                {
                    editor_dragging.set(true);
                }
            },
            onpointerup: move |_| {
                editor_dragging.set(false);
                editor_drag_origin.set(None);
            },
            onpointercancel: move |_| {
                editor_dragging.set(false);
                editor_drag_origin.set(None);
            },
            onmounted: move |event: Event<MountedData>| {
                let mut current = ws.vp.dom.element;
                current.set(Some(event.data()));
                spawn(async move {
                    let Some(element) = ws.vp.dom.element.peek().clone() else {
                        return;
                    };
                    let Ok(rect) = element.get_client_rect().await else {
                        return;
                    };
                    let mut geometry = ws.vp.dom.geometry;
                    geometry.write().size = (rect.size.width, rect.size.height);
                });
            },
            onresize: move |event: Event<ResizeData>| {
                let Ok(size) = event.get_border_box_size() else {
                    return;
                };
                let next = (size.width, size.height);
                let mut geometry = ws.vp.dom.geometry;
                if geometry.peek().size != next {
                    geometry.write().size = next;
                }
            },
            onscroll: move |event: Event<ScrollData>| {
                let mut offset = ws.vp.dom.offset;
                offset.set((event.scroll_left(), event.scroll_top()));
                let ch = (ws.vp.cell_dims)().height;
                if ch <= 0.0 {
                    return;
                }
                let vis_first = (event.scroll_top() / ch).floor().max(0.0) as u32;
                if last_scroll_req() == vis_first {
                    return;
                }
                last_scroll_req.set(vis_first);
                let vis_rows = (event.client_height() as f64 / ch).ceil() as u32 + 1;
                let trigger = (vis_rows as f32 * EDGE_TRIGGER_K).ceil() as u32;
                let rfirst = (ws.vp.first_row)();
                let loaded_len = ws
                    .vp
                    .line_layouts
                    .read()
                    .last()
                    .map_or(0, |line| line.row + line.rows as u32 - rfirst);
                let loaded_end = rfirst.saturating_add(loaded_len);
                let needs_rows = vis_first < rfirst.saturating_add(trigger)
                    || vis_first
                        .saturating_add(vis_rows)
                        .saturating_add(trigger)
                        > loaded_end;
                let _ = send(&FileScrollEvent {
                    top_row: vis_first,
                    needs_rows,
                });
            },
            if source_ready {
                StickyScope {
                    lines: (ws.vp.sticky_lines)(),
                    cell_height: ch,
                    gutter_chars: gw,
                    on_pick: move |row: u32| {
                        let () = From::from(CenterRow {
                            dom: ws.vp.dom,
                            row,
                            char_height: ch,
                        });
                    },
                }
            }
            div { class: "group/editor relative", style: "height:{spacer}px;",
                if source_ready {
                    EditorLines {
                        lines: ws.vp.lines,
                        line_layouts: ws.vp.line_layouts,
                        first_row: ws.vp.first_row,
                        diagnostics: ws.lg.diagnostics,
                        git_line_markers: ws.lg.git_line_markers,
                        wrap_columns: ws.vp.wrap_columns,
                        cell_height: ch,
                        gutter_chars: gw,
                        total_lines: ws.vp.total_lines,
                        cell_dims: ws.vp.cell_dims,
                        ctx_menu: ws.lg.ctx_menu,
                        editor_dragging: ws.vp.editor_dragging,
                        editor_drag_origin: ws.vp.editor_drag_origin,
                        gutter_hover: ws.vp.gutter_hover,
                        hover_pos: ws.lg.hover_pos,
                        hover_diag: ws.lg.hover_diag,
                    }
                    if (ws.cn.sel)().is_empty() {
                        {
                            let mut caret_rows = (ws.cn.carets)()
                                .iter()
                                .map(|caret| caret.row)
                                .collect::<Vec<_>>();
                            caret_rows.push(cur.row);
                            caret_rows.sort_unstable();
                            caret_rows.dedup();
                            rsx! {
                                for row in caret_rows {
                                    {
                                        let top = row as f64 * ch;
                                        let style = format!(
                                            "left:{gutter}px;right:0;top:{top}px;height:{ch}px;",
                                        );
                                        rsx! {
                                            div {
                                                key: "curline{row}",
                                                class: "pointer-events-none absolute z-0 bg-foreground/[0.05]",
                                                style: "{style}",
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    for s in (ws.cn.word_spans)().iter() {
                        {
                            let top = s.row as f64 * ch;
                            let left = gutter + RowX::from((ruler, s.row, s.start)).0;
                            let w = RowSpanWidth::from((ruler, s.row, s.start, s.end)).0;
                            let style = format!("left:{left}px;top:{top}px;height:{ch}px;width:{w}px;");
                            rsx! {
                                div {
                                    key: "word{s.row}-{s.start}",
                                    class: "pointer-events-none absolute z-0 rounded-[2px] bg-foreground/20 ring-1 ring-inset ring-foreground/30",
                                    style: "{style}",
                                }
                            }
                        }
                    }
                    for s in (ws.cn.search_spans)().iter() {
                        {
                            let top = s.row as f64 * ch;
                            let left = gutter + RowX::from((ruler, s.row, s.start)).0;
                            let w = RowSpanWidth::from((ruler, s.row, s.start, s.end)).0;
                            let style = format!("left:{left}px;top:{top}px;height:{ch}px;width:{w}px;");
                            rsx! {
                                div {
                                    key: "search{s.row}-{s.start}",
                                    class: "pointer-events-none absolute z-0 bg-warning/30",
                                    style: "{style}",
                                }
                            }
                        }
                    }
                    for s in (ws.cn.sel)().iter() {
                        {
                            let top = s.row as f64 * ch;
                            let left = gutter + RowX::from((ruler, s.row, s.start)).0;
                            let style = if s.end == u32::MAX {
                                format!("left:{left}px;top:{top}px;height:{ch}px;right:0;")
                            } else {
                                let w = RowSpanWidth::from((ruler, s.row, s.start, s.end)).0;
                                format!("left:{left}px;top:{top}px;height:{ch}px;width:{w}px;")
                            };
                            rsx! {
                                div {
                                    key: "sel{s.row}:{s.start}:{s.end}",
                                    class: "pointer-events-none absolute z-0 bg-primary/20",
                                    style: "{style}",
                                }
                            }
                        }
                    }
                    if !ime_active {
                        div {
                            key: "{cursor_key}",
                            class: "pointer-events-none absolute z-20 rounded-[1px] opacity-0 group-focus-within/editor:opacity-100",
                            style: "{cursor_style}",
                        }
                    }
                    for extra in (ws.cn.carets)().iter().filter(|c| **c != cur) {
                        {
                            let ex = gutter + RowX::from((ruler, extra.row, extra.col)).0;
                            let ey = extra.row as f64 * ch;
                            let style = format!(
                                "left:{ex}px;top:{ey}px;height:{ch}px;width:2px;background-color:currentColor;"
                            );
                            rsx! {
                                div {
                                    key: "caret{extra.row}:{extra.col}",
                                    class: "pointer-events-none absolute z-20 rounded-[1px] opacity-0 group-focus-within/editor:opacity-100",
                                    style: "{style}",
                                }
                            }
                        }
                    }
                    textarea {
                        id: EditorFocus::FILE_INPUT_ID,
                        value: "{ws.typed}",
                        readonly: (ws.doc.read_only)(),
                        onmounted: move |event: Event<MountedData>| {
                            let mut field = ws.vp.dom.field;
                            field.set(Some(event.data()));
                            if (ws.doc.file_view_mode)() != FileViewMode::Note || !(ws.doc.is_markdown)() {
                                () = <()>::from(FocusClaim::from(EditorFocus::FILE));
                            }
                        },
                        class: "absolute z-10 min-w-[2ch] resize-none overflow-hidden whitespace-pre border-0 bg-transparent p-0 outline-none {field_caret}",
                        style: "left:{cx}px;top:{cy}px;height:{ch}px;color:{txtcol};",
                        autocomplete: "off",
                        autocapitalize: "off",
                        spellcheck: "false",
                        oncompositionstart: move |_| {
                            let _ = ImeComposition::from((ws.ime, true));
                        },
                        oncompositionend: move |event: Event<CompositionData>| {
                            let _ = ImeComposition::from((ws.ime, false));
                            let text = event.data().data();
                            if !text.is_empty()
                                && send(&DocumentTextInput {
                                    revision: document_revision,
                                    text,
                                })
                                .is_ok()
                            {
                                let mut typed = ws.typed;
                                typed.set(String::new());
                            }
                        },
                        oninput: move |event: Event<FormData>| {
                            if bool::from(ws.ime) {
                                return;
                            }
                            let text = event.value();
                            if !text.is_empty()
                                && send(&DocumentTextInput {
                                    revision: document_revision,
                                    text,
                                })
                                .is_ok()
                            {
                                let mut typed = ws.typed;
                                typed.set(String::new());
                            }
                        },
                        onkeydown: move |e: Event<KeyboardData>| {
                            e.stop_propagation();
                            if ImeKeyHandled::from((ws.ime, &e)).0 {
                                return;
                            }
                            let _ = KeyClaimed::from((&ws.keys.claim, &e, |_| false));
                            if !e.default_action_enabled() {
                                return;
                            }
                            let _ = bool::from(EditorInput(document_revision, &e, (ws.cn.ed_mode)()));
                        },
                    }
                    {
                        (ws.lg.lsp_hover)().and_then(|state| state.value).map(|h| {
                            let Some(i) = overlay_lines.iter().position(|l| l.line_no == h.line) else {
                                return rsx! {};
                            };
                            let mut hovered = String::new();
                            for span in &overlay_lines[i].spans {
                                hovered.push_str(&span.text);
                            }
                            let hrow = CharRow::from((ruler, h.line, h.col))
                                .0
                                .unwrap_or((ws.vp.first_row)() + i as u32);
                            let top = hrow as f64 * ch + ch;
                            let left = gutter + CharColumnX::from((hovered.as_str(), cell, h.col)).0;
                            rsx! {
                                div {
                                    class: "absolute z-30 max-h-64 max-w-2xl overflow-auto rounded-xl bg-foreground/[0.05] px-3 py-2 text-xs leading-snug text-foreground/90 ring-1 ring-inset ring-primary/20 backdrop-blur-2xl shadow-lg dark:shadow-[0_8px_40px_-12px_rgba(0,0,0,0.7)]",
                                    style: "left:{left}px;top:{top}px;",
                                    for (bi, b) in h.blocks.iter().enumerate() {
                                        if b.code {
                                            div {
                                                key: "b{bi}",
                                                class: "my-1 max-w-full overflow-x-auto whitespace-pre font-mono",
                                                for line in b.lines.iter() {
                                                    div { key: "{line.line_no}",
                                                        for (si, s) in line.spans.iter().enumerate() {
                                                            span { key: "{si}", style: "{String::from(StyledSpanStyle(s))}", "{s.text}" }
                                                        }
                                                    }
                                                }
                                            }
                                        } else {
                                            div {
                                                key: "b{bi}",
                                                class: "whitespace-pre-wrap opacity-80",
                                                "{b.text}"
                                            }
                                        }
                                    }
                                }
                            }
                        })
                    }
                    CodeActionMenu {
                        titles: (ws.lg.code_actions)()
                            .map(|actions| actions.titles)
                            .unwrap_or_default(),
                        selected: (ws.lg.code_actions)()
                            .map(|actions| actions.selected)
                            .unwrap_or_default(),
                        top: cur.row as f64 * ch + ch,
                        left: gutter + RowX::from((ruler, cur.row, cur.col)).0,
                    }
                    if let Some(rename) = (ws.lg.rename)().filter(|rename| rename.open) {
                        RenameInput {
                            top: CharRow::from((ruler, rename.line, rename.col))
                                .0
                                .unwrap_or(cur.row) as f64
                                * ch
                                + ch,
                            left: gutter + LineCharX::from((ruler, rename.line, rename.col)).0,
                            rename,
                        }
                    }
                    {
                        comp_open.then(|| {
                            let (cline, cfrom) = comp_anchor;
                            let crow = CharRow::from((ruler, cline, cfrom)).0.unwrap_or(cur.row);
                            let top = crow as f64 * ch + ch;
                            let left = gutter + LineCharX::from((ruler, cline, cfrom)).0;
                            rsx! {
                                div {
                                    class: "absolute z-40 max-h-56 min-w-48 overflow-auto rounded-lg bg-foreground/[0.06] py-1 text-xs text-foreground/90 ring-1 ring-inset ring-primary/20 backdrop-blur-2xl shadow-lg dark:shadow-[0_8px_40px_-12px_rgba(0,0,0,0.7)]",
                                    style: "left:{left}px;top:{top}px;",
                                    for (i, it) in comp_filtered.iter().enumerate() {
                                        div {
                                            key: "{i}",
                                            class: if i == comp_sel_clamped { "flex items-center gap-2 px-3 py-1 bg-primary/15" } else { "flex items-center gap-2 px-3 py-1" },
                                            onmousedown: move |event: Event<MouseData>| {
                                                event.prevent_default();
                                                let _ = send(&FilePanelPick { index: i as u32 });
                                            },
                                            span { class: "truncate", "{it.label}" }
                                            if !it.detail.is_empty() {
                                                span { class: "ml-auto truncate text-[10px] text-foreground/40", "{it.detail}" }
                                            }
                                        }
                                    }
                                }
                            }
                        })
                    }
                } else {
                    EditorLoadingSkeleton {}
                }
            }
        }
    }
}

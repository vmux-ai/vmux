#![allow(non_snake_case)]

use std::rc::Rc;

use dioxus::html::Modifiers;
use dioxus::html::geometry::{ClientPoint, WheelDelta};
use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;
use unicode_width::UnicodeWidthChar;
use vmux_ecs::scroll::{EDGE_TRIGGER_K, ScrollWindow};
use vmux_ui::hooks::{DeferredSend, send};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::platform::Platform;

use crate::event::*;
pub use container::Page;
#[cfg(test)]
use container::ViewportSizing;

mod container;
mod row;

#[cfg(feature = "host")]
#[::vmux_page::page(
    component = Page,
    subtree,
    states = [vmux_ui::theme::ThemeUiState, vmux_contract::event::TerminalUiState, vmux_api::input::KeyClaimsUiState, crate::event::TerminalHighlightUiState],
    claims = crate::Terminal
)]
pub(crate) struct TerminalPage;

#[derive(Clone, Copy, Default, PartialEq)]
struct Viewport {
    cell: (f64, f64),
    client: (f64, f64),
    origin: (f64, f64),
}

impl Viewport {
    const CONTAINER_ID: &'static str = "term-container";
    const MEASURE_COLS: usize = 80;
    const MEASURE_ROWS: usize = 8;
    #[rustfmt::skip]
    const _TW_SAFELIST: &'static [&'static str] = &[
        "text-ansi-0",  "text-ansi-1",  "text-ansi-2",  "text-ansi-3",
        "text-ansi-4",  "text-ansi-5",  "text-ansi-6",  "text-ansi-7",
        "text-ansi-8",  "text-ansi-9",  "text-ansi-10", "text-ansi-11",
        "text-ansi-12", "text-ansi-13", "text-ansi-14", "text-ansi-15",
        "bg-ansi-0",  "bg-ansi-1",  "bg-ansi-2",  "bg-ansi-3",
        "bg-ansi-4",  "bg-ansi-5",  "bg-ansi-6",  "bg-ansi-7",
        "bg-ansi-8",  "bg-ansi-9",  "bg-ansi-10", "bg-ansi-11",
        "bg-ansi-12", "bg-ansi-13", "bg-ansi-14", "bg-ansi-15",
        "text-term-bg", "bg-term-fg",
        "border-ansi-1",
    ];

    fn cell_at(&self, at: ClientPoint, padding: f64) -> Option<(u16, u16)> {
        let (cw, ch) = self.cell;
        if cw <= 0.0 || ch <= 0.0 {
            return None;
        }
        let col = ((at.x - self.origin.0 - padding) / cw).floor().max(0.0);
        let row = ((at.y - self.origin.1 - padding) / ch).floor().max(0.0);
        Some((col as u16, row as u16))
    }

    fn container_resized(&mut self, client: (f64, f64), padding: f64) -> bool {
        if !client.0.is_finite()
            || !client.1.is_finite()
            || client.0 <= 2.0 * padding + 1.0
            || client.1 <= 2.0 * padding + 1.0
        {
            return false;
        }
        self.client = client;
        true
    }

    fn cell_measured(&mut self, cell: (f64, f64)) {
        if cell.0.is_finite() && cell.1.is_finite() && cell.0 > 0.0 && cell.1 > 0.0 {
            self.cell = cell;
        }
    }

    fn cell_style(&self) -> String {
        let (cw, ch) = self.cell;
        if cw > 0.0 && ch > 0.0 {
            format!("--cw:{cw}px;--ch:{ch}px;")
        } else {
            String::new()
        }
    }

    fn key_context(alt: bool, copy_mode: bool) -> Vec<String> {
        let mut context = vec!["terminal".to_string()];
        if alt {
            context.push("terminal.alt".to_string());
        }
        if copy_mode {
            context.push("terminal.copy-mode".to_string());
        }
        context
    }

    fn announce(&self, padding: f64) -> bool {
        let (cw, ch) = self.cell;
        if cw <= 0.0
            || ch <= 0.0
            || self.client.0 <= 2.0 * padding + cw
            || self.client.1 <= 2.0 * padding + ch
        {
            return false;
        }
        let result = DeferredSend::new(&TermResizeEvent {
            char_width: cw as f32,
            char_height: ch as f32,
            viewport_width: (self.client.0 - 2.0 * padding) as f32,
            viewport_height: (self.client.1 - 2.0 * padding) as f32,
        })
        .send();
        #[cfg(feature = "host")]
        if let Err(error) = &result {
            bevy_log::warn!(%error, "terminal viewport report failed");
        }
        result.is_ok()
    }
}

#[derive(Clone, Copy)]
struct ContainerLocator {
    container: Signal<Option<Rc<MountedData>>>,
    theme: Memo<Option<TermThemeEvent>>,
    viewport: Signal<Viewport>,
}

impl ContainerLocator {
    fn locate(mut self) {
        spawn(async move {
            let Some(element) = (self.container)() else {
                return;
            };
            for _ in 0..16 {
                if let Ok(rect) = element.get_client_rect().await {
                    let padding =
                        self.theme.peek().as_ref().map(|t| t.padding).unwrap_or(4.0) as f64;
                    let mut view = self.viewport.write();
                    if view.container_resized((rect.size.width, rect.size.height), padding) {
                        view.origin = (rect.origin.x, rect.origin.y);
                        return;
                    }
                }
                Platform::sleep(32).await;
            }
        });
    }
}

struct ThemeStyle(TermThemeEvent);

impl ThemeStyle {
    fn css(&self) -> String {
        let t = &self.0;
        let mut s = if t.follow_app_theme {
            "--term-fg:var(--foreground);--term-bg:var(--background);--term-cursor:var(--foreground);".to_string()
        } else {
            let [fr, fg, fb] = t.foreground.components();
            let [br, bg, bb] = t.background.components();
            let [cr, cg, cb] = t.cursor.components();
            format!(
                "--term-fg:rgb({fr},{fg},{fb});--term-bg:rgb({br},{bg},{bb});--term-cursor:rgb({cr},{cg},{cb});"
            )
        };
        for (i, color) in t.ansi.iter().enumerate() {
            let [r, g, b] = color.components();
            s.push_str(&format!("--ansi-{i}:rgb({r},{g},{b});"));
        }
        if !t.font_family.is_empty() {
            let escaped = Self::escape_css_string(&t.font_family);
            if !escaped.is_empty() {
                s.push_str(&format!("font-family:\"{escaped}\",var(--font-mono);"));
            }
        }
        if t.font_size > 0.0 {
            s.push_str(&format!("font-size:{}px;", t.font_size));
        }
        if t.line_height > 0.0 {
            s.push_str(&format!("line-height:{};", t.line_height));
        }
        s
    }

    fn escape_css_string(value: &str) -> String {
        let mut out = String::with_capacity(value.len());
        for ch in value.chars() {
            if ch.is_control() {
                continue;
            }
            if ch == '\\' || ch == '"' {
                out.push('\\');
            }
            out.push(ch);
        }
        out
    }
}

struct TerminalTitle(String);

impl TerminalTitle {
    fn localized(&self) -> String {
        if self.0 == "Terminal" {
            translate("command-terminal")
        } else if let Some(detail) = self
            .0
            .strip_prefix("Terminal (")
            .and_then(|value| value.strip_suffix(')'))
        {
            translate_with(
                "command-terminal-path",
                &[("path", TranslationValue::String(detail))],
            )
        } else {
            self.0.clone()
        }
    }
}

#[derive(Clone, Copy)]
struct MouseInput {
    viewport: Viewport,
    padding: f64,
}

impl MouseInput {
    fn button(self, e: &Event<MouseData>, pressed: bool) {
        if let Some((col, row)) = self.viewport.cell_at(e.client_coordinates(), self.padding) {
            let button = match e.trigger_button() {
                Some(MouseButton::Primary) => 0,
                Some(MouseButton::Auxiliary) => 1,
                Some(MouseButton::Secondary) => 2,
                _ => 0,
            };
            Self::emit(button, col, row, e.modifiers(), pressed, false);
        }
    }

    fn motion(self, e: &Event<MouseData>, last_mouse_cell: &mut Signal<(i32, i32)>) {
        if let Some((col, row)) = self.viewport.cell_at(e.client_coordinates(), self.padding) {
            let last = (*last_mouse_cell)();
            if col as i32 == last.0 && row as i32 == last.1 {
                return;
            }
            last_mouse_cell.set((col as i32, row as i32));
            let held = e.held_buttons();
            let button = if held.contains(MouseButton::Primary) {
                0
            } else if held.contains(MouseButton::Auxiliary) {
                1
            } else if held.contains(MouseButton::Secondary) {
                2
            } else {
                3
            };
            Self::emit(button, col, row, e.modifiers(), true, true);
        }
    }

    fn emit(button: u8, col: u16, row: u16, mods: Modifiers, pressed: bool, moving: bool) {
        let mut modifiers = 0u8;
        if mods.contains(Modifiers::CONTROL) {
            modifiers |= MOD_CTRL;
        }
        if mods.contains(Modifiers::ALT) {
            modifiers |= MOD_ALT;
        }
        if mods.contains(Modifiers::SHIFT) {
            modifiers |= MOD_SHIFT;
        }
        if mods.contains(Modifiers::META) {
            modifiers |= MOD_SUPER;
        }
        let _ = send(&TermMouseEvent {
            button,
            col,
            row,
            modifiers,
            pressed,
            moving,
        });
    }
}

#[derive(Clone, Copy)]
struct ViewportScroll {
    viewport: Viewport,
    padding: f64,
}

impl ViewportScroll {
    fn wheel(self, e: &Event<WheelData>, wheel_accum: &mut Signal<f64>) {
        let (_, ch) = self.viewport.cell;
        let line_px = if ch > 0.0 { ch } else { 16.0 };
        let px = match e.data().delta() {
            WheelDelta::Pixels(delta) => delta.y,
            WheelDelta::Lines(delta) => delta.y * line_px,
            WheelDelta::Pages(delta) => delta.y * line_px * 3.0,
        };
        let total = (*wheel_accum)() + px;
        let notches = (total / line_px).trunc();
        wheel_accum.set(total - notches * line_px);
        let count = (notches as i32).clamp(-10, 10);
        if count == 0 {
            return;
        }
        if let Some((col, row)) = self.viewport.cell_at(e.client_coordinates(), self.padding) {
            let button = if count < 0 { 64 } else { 65 };
            let modifiers = e.modifiers();
            for _ in 0..count.unsigned_abs() {
                MouseInput::emit(button, col, row, modifiers, true, false);
            }
        }
    }

    fn scroll(
        self,
        e: &Event<ScrollData>,
        total_rows: u32,
        loaded_first: u32,
        loaded_len: u32,
        following: &mut Signal<bool>,
        last_scroll_req: &mut Signal<u32>,
    ) {
        let (_, ch) = self.viewport.cell;
        if ch <= 0.0 {
            return;
        }
        let scrolled = e.scroll_top();
        let visible = e.client_height() as f64;
        let vis_first = (((scrolled - self.padding) / ch).floor()).max(0.0) as u32;
        let vis_rows = (visible / ch).ceil() as u32 + 1;
        let follow = e.scroll_height() as f64 - scrolled - visible <= ch.max(2.0) + 1.0;
        if follow != *following.peek() {
            following.set(follow);
            last_scroll_req.set(if follow { u32::MAX } else { vis_first });
            let _ = send(&TermScrollEvent {
                top_row: vis_first,
                follow,
            });
            if follow {
                return;
            }
        }
        if follow {
            return;
        }
        let trigger = (vis_rows as f32 * EDGE_TRIGGER_K).ceil() as u32;
        if ScrollWindow::new(total_rows, vis_first, vis_rows).needs_refetch(
            loaded_first,
            loaded_len,
            trigger,
        ) && (*last_scroll_req)() != vis_first
        {
            last_scroll_req.set(vis_first);
            let _ = send(&TermScrollEvent {
                top_row: vis_first,
                follow: false,
            });
        }
    }
}

#[derive(Clone, Copy)]
struct RowSelection {
    range: Option<TermSelectionRange>,
    doc_row: u32,
    history: u32,
    total_cols: u16,
}

impl RowSelection {
    fn cols(self) -> Option<(usize, usize)> {
        let sel = self.range?;
        let row = u16::try_from(self.doc_row.checked_sub(self.history)?).ok()?;
        let (lo_row, hi_row) = (
            sel.start_row.min(sel.end_row),
            sel.start_row.max(sel.end_row),
        );
        if row < lo_row || row > hi_row {
            return None;
        }
        let (sr, sc, er, ec) = if sel.is_block {
            (
                lo_row,
                sel.start_col.min(sel.end_col),
                hi_row,
                sel.start_col.max(sel.end_col),
            )
        } else if (sel.start_row, sel.start_col) <= (sel.end_row, sel.end_col) {
            (sel.start_row, sel.start_col, sel.end_row, sel.end_col)
        } else {
            (sel.end_row, sel.end_col, sel.start_row, sel.start_col)
        };
        let (start, end_exclusive) = if sel.is_block || sr == er {
            (sc as usize, ec as usize + 1)
        } else if row == sr {
            (sc as usize, self.total_cols as usize)
        } else if row == er {
            (0, ec as usize + 1)
        } else {
            (0, self.total_cols as usize)
        };
        (end_exclusive > start).then_some((start, end_exclusive))
    }
}

pub(super) struct SpanCursorRange<'a>(pub(super) &'a TermSpan);

impl SpanCursorRange<'_> {
    pub(super) fn range(self, col: u16) -> (usize, usize) {
        let target_grid_col = col.saturating_sub(self.0.col);
        let chars: Vec<char> = self.0.text.chars().collect();
        let mut i = 0usize;
        let mut grid_col_acc = 0u16;
        while i < chars.len() {
            let w = chars[i].width().unwrap_or(1) as u16;
            if grid_col_acc >= target_grid_col && (w > 0 || i == 0) {
                break;
            }
            grid_col_acc += w;
            i += 1;
        }
        let start = i;
        let mut end = (start + 1).min(chars.len());
        while end < chars.len() && chars[end].width().unwrap_or(1) == 0 {
            end += 1;
        }
        (start, end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::cell::{Cell, RefCell};

    use rkyv::rancor;
    use vmux_api::BinEvent;
    #[cfg(feature = "host")]
    use vmux_api::page::UiPermissionQuery;
    use vmux_api::terminal::CursorStyle;
    use vmux_ui::transport::{HostBinding, PageHost};

    struct SizingHost {
        revision: Cell<u64>,
        reports: RefCell<Vec<(u64, TermResizeEvent)>>,
    }

    impl SizingHost {
        fn new() -> Rc<Self> {
            Rc::new(Self {
                revision: Cell::new(1),
                reports: RefCell::new(Vec::new()),
            })
        }

        fn rebind(&self) {
            self.reports.borrow_mut().clear();
            self.revision.set(self.revision.get() + 1);
        }

        fn binding(self: &Rc<Self>) -> HostBinding {
            let send_host = Rc::clone(self);
            let rev_host = Rc::clone(self);
            HostBinding::new(PageHost {
                send: Box::new(move |id, bytes| {
                    if id == TermResizeEvent::id() {
                        let event =
                            rkyv::from_bytes::<TermResizeEvent, rancor::Error>(bytes).unwrap();
                        send_host
                            .reports
                            .borrow_mut()
                            .push((send_host.revision.get(), event));
                    }
                    Ok(())
                }),
                navigation_revision: Some(Box::new(move || rev_host.revision.get())),
                ..PageHost::default()
            })
        }
    }

    #[component]
    fn MeasuredViewport() -> Element {
        let viewport = use_signal(|| Viewport {
            cell: (8.0, 16.0),
            client: (1288.0, 1008.0),
            ..Default::default()
        });
        rsx! { ViewportSizing { viewport, padding: 4.0 } }
    }

    #[test]
    fn reused_page_reannounces_unchanged_geometry_to_its_new_binding() {
        let host = SizingHost::new();
        let mut dom = VirtualDom::new(MeasuredViewport);
        dom.provide_root_context(host.binding());
        dom.rebuild_to_vec();
        dom.render_immediate_to_vec();
        dom.render_immediate_to_vec();
        assert_eq!(host.reports.borrow().len(), 1);
        host.rebind();
        dom.mark_all_dirty();
        dom.render_immediate_to_vec();
        dom.render_immediate_to_vec();
        let reports = host.reports.borrow();
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].0, 2);
        assert_eq!(
            (reports[0].1.viewport_width, reports[0].1.viewport_height),
            (1280.0, 1000.0)
        );
        drop(reports);
        dom.mark_all_dirty();
        dom.render_immediate_to_vec();
        dom.render_immediate_to_vec();
        assert_eq!(host.reports.borrow().len(), 1);
    }

    #[cfg(feature = "host")]
    #[test]
    fn process_specific_terminal_pages_can_exchange_their_state_and_input() {
        let permissions = TerminalPage::page().page_permissions();
        for permission in ["TerminalUiState", "TermResizeEvent", "KeyClaimsUiState"] {
            assert!(
                UiPermissionQuery::new("vmux://terminal/29876", permission)
                    .allowed_by_page(&permissions)
            );
        }
    }

    #[test]
    fn row_selection_maps_document_rows_using_scrollback_history_without_u16_wrap() {
        let selection = Some(TermSelectionRange {
            start_col: 2,
            start_row: 1,
            end_col: 5,
            end_row: 1,
            is_block: false,
        });
        assert_eq!(
            RowSelection {
                range: selection,
                doc_row: 1,
                history: 100,
                total_cols: 80,
            }
            .cols(),
            None
        );
        assert_eq!(
            RowSelection {
                range: selection,
                doc_row: 101,
                history: 100,
                total_cols: 80,
            }
            .cols(),
            Some((2, 6))
        );
        assert_eq!(
            RowSelection {
                range: selection,
                doc_row: 65_537,
                history: 0,
                total_cols: 80,
            }
            .cols(),
            None
        );
    }

    #[test]
    fn theme_style_inherits_app_surface_tokens_when_following_app_theme() {
        let mut theme = TermThemeEvent {
            foreground: [31, 35, 40].into(),
            background: [255, 255, 255].into(),
            cursor: [9, 105, 218].into(),
            ansi: [[0, 0, 0]; 16].into(),
            font_family: String::new(),
            font_size: 14.0,
            line_height: 1.2,
            padding: 4.0,
            cursor_style: CursorStyle::Block,
            cursor_blink: true,
            follow_app_theme: true,
        };
        let auto_style = ThemeStyle(theme.clone()).css();
        assert!(auto_style.contains("--term-bg:var(--background);"));
        assert!(auto_style.contains("--term-fg:var(--foreground);"));
        assert!(!auto_style.contains("rgb(255,255,255)"));

        theme.follow_app_theme = false;
        let custom_style = ThemeStyle(theme).css();
        assert!(custom_style.contains("--term-bg:rgb(255,255,255);"));
        assert!(custom_style.contains("--term-fg:rgb(31,35,40);"));
    }

    #[test]
    fn cursor_char_range_keeps_combining_marks_and_variation_selectors_with_base_cell() {
        let combining = TermSpan {
            col: 0,
            text: "e\u{0301}ab".to_string(),
            grid_cols: 3,
            ..Default::default()
        };
        assert_eq!(SpanCursorRange(&combining).range(0), (0, 2));
        assert_eq!(SpanCursorRange(&combining).range(1), (2, 3));
        assert_eq!(SpanCursorRange(&combining).range(2), (3, 4));

        let emoji = TermSpan {
            col: 0,
            text: "\u{263A}\u{FE0F}x".to_string(),
            grid_cols: 2,
            ..Default::default()
        };
        assert_eq!(SpanCursorRange(&emoji).range(0), (0, 2));
        assert_eq!(SpanCursorRange(&emoji).range(1), (2, 3));
    }
}

#![allow(non_snake_case)]

use std::rc::Rc;

use dioxus::html::Modifiers;
use dioxus::html::geometry::{ClientPoint, WheelDelta};
use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;
use unicode_width::UnicodeWidthChar;
use vmux_ecs::scroll::EDGE_TRIGGER_K;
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
}

struct ViewportCell(Option<(u16, u16)>);

impl From<(Viewport, ClientPoint, f64)> for ViewportCell {
    fn from((viewport, at, padding): (Viewport, ClientPoint, f64)) -> Self {
        let (cw, ch) = viewport.cell;
        if cw <= 0.0 || ch <= 0.0 {
            return Self(None);
        }
        let col = ((at.x - viewport.origin.0 - padding) / cw).floor().max(0.0);
        let row = ((at.y - viewport.origin.1 - padding) / ch).floor().max(0.0);
        Self(Some((col as u16, row as u16)))
    }
}

struct ViewportResizeApplied(bool);

impl From<(&mut Viewport, (f64, f64), f64)> for ViewportResizeApplied {
    fn from((viewport, client, padding): (&mut Viewport, (f64, f64), f64)) -> Self {
        if !client.0.is_finite()
            || !client.1.is_finite()
            || client.0 <= 2.0 * padding + 1.0
            || client.1 <= 2.0 * padding + 1.0
        {
            return Self(false);
        }
        viewport.client = client;
        Self(true)
    }
}

impl From<Viewport> for String {
    fn from(viewport: Viewport) -> Self {
        let (cw, ch) = viewport.cell;
        if cw > 0.0 && ch > 0.0 {
            format!("--cw:{cw}px;--ch:{ch}px;")
        } else {
            Self::new()
        }
    }
}

struct ViewportAnnounced(bool);

impl From<(Viewport, f64)> for ViewportAnnounced {
    fn from((viewport, padding): (Viewport, f64)) -> Self {
        let (cw, ch) = viewport.cell;
        if cw <= 0.0
            || ch <= 0.0
            || viewport.client.0 <= 2.0 * padding + cw
            || viewport.client.1 <= 2.0 * padding + ch
        {
            return Self(false);
        }
        let result = <()>::try_from(DeferredSend(&TermResizeEvent {
            char_width: cw as f32,
            char_height: ch as f32,
            viewport_width: (viewport.client.0 - 2.0 * padding) as f32,
            viewport_height: (viewport.client.1 - 2.0 * padding) as f32,
        }));
        #[cfg(feature = "host")]
        if let Err(error) = &result {
            bevy_log::warn!(%error, "terminal viewport report failed");
        }
        Self(result.is_ok())
    }
}

#[derive(Clone, Copy)]
struct ContainerLocator {
    container: Signal<Option<Rc<MountedData>>>,
    theme: Memo<Option<TermThemeEvent>>,
    viewport: Signal<Viewport>,
}

struct ContainerLocation;

impl From<ContainerLocator> for ContainerLocation {
    fn from(mut locator: ContainerLocator) -> Self {
        spawn(async move {
            let Some(element) = (locator.container)() else {
                return;
            };
            for _ in 0..16 {
                if let Ok(rect) = element.get_client_rect().await {
                    let padding = locator
                        .theme
                        .peek()
                        .as_ref()
                        .map(|t| t.padding)
                        .unwrap_or(4.0) as f64;
                    let mut view = locator.viewport.write();
                    if ViewportResizeApplied::from((
                        &mut *view,
                        (rect.size.width, rect.size.height),
                        padding,
                    ))
                    .0
                    {
                        view.origin = (rect.origin.x, rect.origin.y);
                        return;
                    }
                }
                Platform::Sleep(32).await;
            }
        });
        Self
    }
}

struct ThemeStyle(TermThemeEvent);

impl From<ThemeStyle> for String {
    fn from(style: ThemeStyle) -> Self {
        let t = &style.0;
        let mut s = if t.follow_app_theme {
            "--term-fg:var(--foreground);--term-bg:var(--background);--term-cursor:var(--foreground);".to_string()
        } else {
            let [fr, fg, fb] = t.foreground.0;
            let [br, bg, bb] = t.background.0;
            let [cr, cg, cb] = t.cursor.0;
            format!(
                "--term-fg:rgb({fr},{fg},{fb});--term-bg:rgb({br},{bg},{bb});--term-cursor:rgb({cr},{cg},{cb});"
            )
        };
        for (i, color) in t.ansi.iter().enumerate() {
            let [r, g, b] = color.0;
            s.push_str(&format!("--ansi-{i}:rgb({r},{g},{b});"));
        }
        if !t.font_family.is_empty() {
            let mut escaped = String::with_capacity(t.font_family.len());
            for ch in t.font_family.chars() {
                if ch.is_control() {
                    continue;
                }
                if ch == '\\' || ch == '"' {
                    escaped.push('\\');
                }
                escaped.push(ch);
            }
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
}

struct TerminalTitle(String);

impl From<TerminalTitle> for String {
    fn from(title: TerminalTitle) -> Self {
        if title.0 == "Terminal" {
            translate("command-terminal")
        } else if let Some(detail) = title
            .0
            .strip_prefix("Terminal (")
            .and_then(|value| value.strip_suffix(')'))
        {
            translate_with(
                "command-terminal-path",
                &[("path", TranslationValue::String(detail))],
            )
        } else {
            title.0
        }
    }
}

struct MouseEventDispatch;

impl From<(u8, u16, u16, Modifiers, bool, bool)> for MouseEventDispatch {
    fn from(
        (button, col, row, mods, pressed, moving): (u8, u16, u16, Modifiers, bool, bool),
    ) -> Self {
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
        Self
    }
}

struct MouseButtonInput<'a> {
    viewport: Viewport,
    padding: f64,
    event: &'a Event<MouseData>,
    pressed: bool,
}

impl From<MouseButtonInput<'_>> for MouseEventDispatch {
    fn from(input: MouseButtonInput<'_>) -> Self {
        if let Some((col, row)) = ViewportCell::from((
            input.viewport,
            input.event.client_coordinates(),
            input.padding,
        ))
        .0
        {
            let button = match input.event.trigger_button() {
                Some(MouseButton::Primary) => 0,
                Some(MouseButton::Auxiliary) => 1,
                Some(MouseButton::Secondary) => 2,
                _ => 0,
            };
            return Self::from((
                button,
                col,
                row,
                input.event.modifiers(),
                input.pressed,
                false,
            ));
        }
        Self
    }
}

struct MouseMotionInput<'a> {
    viewport: Viewport,
    padding: f64,
    event: &'a Event<MouseData>,
    last_mouse_cell: &'a mut Signal<(i32, i32)>,
}

impl From<MouseMotionInput<'_>> for MouseEventDispatch {
    fn from(input: MouseMotionInput<'_>) -> Self {
        if let Some((col, row)) = ViewportCell::from((
            input.viewport,
            input.event.client_coordinates(),
            input.padding,
        ))
        .0
        {
            let last = (*input.last_mouse_cell)();
            if col as i32 == last.0 && row as i32 == last.1 {
                return Self;
            }
            input.last_mouse_cell.set((col as i32, row as i32));
            let held = input.event.held_buttons();
            let button = if held.contains(MouseButton::Primary) {
                0
            } else if held.contains(MouseButton::Auxiliary) {
                1
            } else if held.contains(MouseButton::Secondary) {
                2
            } else {
                3
            };
            return Self::from((button, col, row, input.event.modifiers(), true, true));
        }
        Self
    }
}

struct ViewportScrollApplied;

struct ViewportWheelInput<'a> {
    viewport: Viewport,
    padding: f64,
    event: &'a Event<WheelData>,
    wheel_accum: &'a mut Signal<f64>,
}

impl From<ViewportWheelInput<'_>> for ViewportScrollApplied {
    fn from(input: ViewportWheelInput<'_>) -> Self {
        let (_, ch) = input.viewport.cell;
        let line_px = if ch > 0.0 { ch } else { 16.0 };
        let px = match input.event.data().delta() {
            WheelDelta::Pixels(delta) => delta.y,
            WheelDelta::Lines(delta) => delta.y * line_px,
            WheelDelta::Pages(delta) => delta.y * line_px * 3.0,
        };
        let total = (*input.wheel_accum)() + px;
        let notches = (total / line_px).trunc();
        input.wheel_accum.set(total - notches * line_px);
        let count = (notches as i32).clamp(-10, 10);
        if count == 0 {
            return Self;
        }
        if let Some((col, row)) = ViewportCell::from((
            input.viewport,
            input.event.client_coordinates(),
            input.padding,
        ))
        .0
        {
            let button = if count < 0 { 64 } else { 65 };
            let modifiers = input.event.modifiers();
            for _ in 0..count.unsigned_abs() {
                let _ = MouseEventDispatch::from((button, col, row, modifiers, true, false));
            }
        }
        Self
    }
}

struct ViewportScrollInput<'a> {
    viewport: Viewport,
    padding: f64,
    event: &'a Event<ScrollData>,
    loaded_first: u32,
    loaded_len: u32,
    following: &'a mut Signal<bool>,
    last_scroll_req: &'a mut Signal<u32>,
}

impl From<ViewportScrollInput<'_>> for ViewportScrollApplied {
    fn from(input: ViewportScrollInput<'_>) -> Self {
        let (_, ch) = input.viewport.cell;
        if ch <= 0.0 {
            return Self;
        }
        let scrolled = input.event.scroll_top();
        let visible = input.event.client_height() as f64;
        let vis_first = (((scrolled - input.padding) / ch).floor()).max(0.0) as u32;
        let vis_rows = (visible / ch).ceil() as u32 + 1;
        let follow = input.event.scroll_height() as f64 - scrolled - visible <= ch.max(2.0) + 1.0;
        if follow != *input.following.peek() {
            input.following.set(follow);
            input
                .last_scroll_req
                .set(if follow { u32::MAX } else { vis_first });
            let _ = send(&TermScrollEvent {
                top_row: vis_first,
                follow,
            });
            if follow {
                return Self;
            }
        }
        if follow {
            return Self;
        }
        let trigger = (vis_rows as f32 * EDGE_TRIGGER_K).ceil() as u32;
        let loaded_end = input.loaded_first.saturating_add(input.loaded_len);
        let needs_refetch = vis_first < input.loaded_first.saturating_add(trigger)
            || vis_first.saturating_add(vis_rows).saturating_add(trigger) > loaded_end;
        if needs_refetch && (*input.last_scroll_req)() != vis_first {
            input.last_scroll_req.set(vis_first);
            let _ = send(&TermScrollEvent {
                top_row: vis_first,
                follow: false,
            });
        }
        Self
    }
}

#[derive(Clone, Copy)]
struct RowSelection {
    range: Option<TermSelectionRange>,
    doc_row: u32,
    history: u32,
    total_cols: u16,
}

impl From<RowSelection> for Option<(usize, usize)> {
    fn from(selection: RowSelection) -> Self {
        let sel = selection.range?;
        let row = u16::try_from(selection.doc_row.checked_sub(selection.history)?).ok()?;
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
            (sc as usize, selection.total_cols as usize)
        } else if row == er {
            (0, ec as usize + 1)
        } else {
            (0, selection.total_cols as usize)
        };
        (end_exclusive > start).then_some((start, end_exclusive))
    }
}

pub(super) struct SpanCursorRange<'a>(pub(super) &'a TermSpan, pub(super) u16);

impl From<SpanCursorRange<'_>> for (usize, usize) {
    fn from(SpanCursorRange(span, col): SpanCursorRange<'_>) -> Self {
        let target_grid_col = col.saturating_sub(span.col);
        let chars: Vec<char> = span.text.chars().collect();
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
    use vmux_api::page::{UiPermissionCheck, UiPermissionQuery};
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
            HostBinding::from(PageHost {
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
        let permissions = vmux_api::UiEventPermissions::from(TerminalPage::page());
        for permission in ["TerminalUiState", "TermResizeEvent", "KeyClaimsUiState"] {
            assert!(bool::from(UiPermissionCheck(
                UiPermissionQuery {
                    page_url: "vmux://terminal/29876",
                    permission,
                },
                [&permissions],
            )));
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
            Option::<(usize, usize)>::from(RowSelection {
                range: selection,
                doc_row: 1,
                history: 100,
                total_cols: 80,
            }),
            None
        );
        assert_eq!(
            Option::from(RowSelection {
                range: selection,
                doc_row: 101,
                history: 100,
                total_cols: 80,
            }),
            Some((2, 6))
        );
        assert_eq!(
            Option::<(usize, usize)>::from(RowSelection {
                range: selection,
                doc_row: 65_537,
                history: 0,
                total_cols: 80,
            }),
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
        let auto_style = String::from(ThemeStyle(theme.clone()));
        assert!(auto_style.contains("--term-bg:var(--background);"));
        assert!(auto_style.contains("--term-fg:var(--foreground);"));
        assert!(!auto_style.contains("rgb(255,255,255)"));

        theme.follow_app_theme = false;
        let custom_style = String::from(ThemeStyle(theme));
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
        assert_eq!(
            <(usize, usize)>::from(SpanCursorRange(&combining, 0)),
            (0, 2)
        );
        assert_eq!(
            <(usize, usize)>::from(SpanCursorRange(&combining, 1)),
            (2, 3)
        );
        assert_eq!(
            <(usize, usize)>::from(SpanCursorRange(&combining, 2)),
            (3, 4)
        );

        let emoji = TermSpan {
            col: 0,
            text: "\u{263A}\u{FE0F}x".to_string(),
            grid_cols: 2,
            ..Default::default()
        };
        assert_eq!(<(usize, usize)>::from(SpanCursorRange(&emoji, 0)), (0, 2));
        assert_eq!(<(usize, usize)>::from(SpanCursorRange(&emoji, 1)), (2, 3));
    }
}

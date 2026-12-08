use std::collections::BTreeMap;
use std::rc::Rc;

use crate::event::{TerminalHighlightRequest, TerminalHighlightUiState};
use dioxus::prelude::*;
use regex::RegexBuilder;
use vmux_api::command_bar::PromptRequest;
use vmux_ecs::scroll::BottomPadding;
use vmux_ui::agent_accent::AgentAccent;
use vmux_ui::components::badge::Badge;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::input::{Input, InputSize};
use vmux_ui::favicon::{Favicon, FaviconSource};
use vmux_ui::hooks::{Unclaimed, send, use_key_claim, use_theme, use_ui_state};
use vmux_ui::i18n::translate;
use vmux_ui::matrix_rain::MatrixRain;
use vmux_ui::prompt_ghost::PromptGhost;

use super::Viewport;
use super::row::TerminalRow;
use crate::event::{TermCursor, TermSelectionRange, TermThemeEvent};
use crate::ui::state::{TerminalRowState, TerminalState};

pub(super) struct ThemeStyle(pub(super) TermThemeEvent);

impl ThemeStyle {
    pub(super) fn css(&self) -> String {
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
            s.push_str(&format!(
                "font-family:\"{}\",var(--font-mono);",
                t.font_family
            ));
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

#[component]
pub(super) fn ViewportSizing(viewport: Signal<Viewport>, padding: f64) -> Element {
    let revision = vmux_ui::transport::HostBinding::current()
        .map_or(0, |binding| binding.navigation_revision());
    let reported = use_hook(|| Rc::new(std::cell::Cell::new(None)));
    use_effect(use_reactive!(|revision, padding| {
        let view = viewport();
        let current = (revision, view.cell, view.client, padding);
        if reported.get() != Some(current) && view.announce(padding) {
            reported.set(Some(current));
        }
    }));
    rsx! {}
}

#[component]
pub fn Page() -> Element {
    use_theme();
    let terminal = TerminalState::use_state();
    let mut following = use_signal(|| true);
    let mut last_scroll_req = use_signal(|| u32::MAX);
    let mut viewport = use_signal(Viewport::default);
    let mut container = use_signal(|| None::<Rc<MountedData>>);
    let mut last_mouse_cell = use_signal(|| (-1i32, -1i32));
    let mut wheel_accum = use_signal(|| 0.0f64);
    let highlight = use_ui_state::<TerminalHighlightUiState>().state;
    let highlight_snapshot = highlight.read().clone();
    let highlight_open = highlight_snapshot.open;
    let highlight_query = highlight_snapshot.query;
    let key_highlight_open = highlight_open;
    let key_highlight_query = highlight_query.clone();
    let keys = use_key_claim(Unclaimed::Forwards, move || {
        Viewport::key_context((terminal.alt)(), (terminal.copy_mode)())
    });

    let theme: Option<TermThemeEvent> = (terminal.theme)();
    let theme_style = Viewport::theme_style(theme.clone());
    let cursor_style = theme
        .as_ref()
        .map(|t| t.cursor_style)
        .unwrap_or(vmux_api::terminal::CursorStyle::Block);
    let padding = theme.map(|t| t.padding).unwrap_or(4.0) as f64;
    let cell_style = viewport().cell_style();
    let passthrough = (terminal.alt)() || (terminal.copy_mode)() || (terminal.mouse)();
    let overflow_class = if passthrough {
        "overflow-hidden"
    } else {
        "overflow-auto"
    };
    let _ = Viewport::localized_terminal_title(&(terminal.raw_title)());

    rsx! {
        ViewportSizing { viewport, padding }
        div {
            id: Viewport::CONTAINER_ID,
            "data-vmux-initial-scroll": if passthrough { "0" } else { "bottom" },
            "data-vmux-follow-scroll": (following() && !passthrough).to_string(),
            "data-vmux-preserve-scroll": "auto",
            tabindex: "0",
            class: "relative h-full w-full {overflow_class} bg-term-bg text-term-fg font-mono text-sm leading-tight select-none outline-none",
            style: "{theme_style}{cell_style}",
            onmounted: move |e: Event<MountedData>| async move {
                container.set(Some(e.data()));
                Viewport::locate_container(container, terminal.theme, viewport);
                if let Err(error) = e.data().set_focus(true).await {
                    tracing::warn!("focusing the terminal failed: {error:?}");
                }
            },
            onresize: move |event: Event<ResizeData>| {
                if let Ok(size) = event.get_border_box_size() {
                    viewport.write().container_resized((size.width, size.height), padding);
                }
                Viewport::locate_container(container, terminal.theme, viewport);
            },
            onmousedown: move |e: Event<MouseData>| viewport().handle_mouse_button(&e, padding, true),
            onkeydown: move |e: Event<KeyboardData>| {
                let mods = e.modifiers();
                let key_text = e.key().to_string();
                if (mods.ctrl() || mods.meta()) && mods.shift() && key_text.eq_ignore_ascii_case("f")
                {
                    e.prevent_default();
                    let _ = send(&TerminalHighlightRequest {
                        open: !key_highlight_open,
                        query: key_highlight_query.clone(),
                    });
                    return;
                }
                if (mods.ctrl() || mods.meta()) && mods.shift() && key_text.eq_ignore_ascii_case("s")
                {
                    e.prevent_default();
                    let history = (terminal.total_rows)()
                        .saturating_sub(u32::from((terminal.screen_rows)()));
                    let snippet = TerminalExcerpt(&terminal.rows.read()).extract(
                        (terminal.selection)(),
                        history,
                        &key_highlight_query,
                    );
                    if !snippet.is_empty() {
                        let _ = send(&PromptRequest {
                            text: format!("Investigate this terminal output:\n```\n{snippet}\n```"),
                            target_url: None,
                            attachments: Vec::new(),
                        });
                    }
                    return;
                }
                keys.on_keydown(&e, |_| false);
            },
            onmouseup: move |e: Event<MouseData>| viewport().handle_mouse_button(&e, padding, false),
            onmousemove: move |e: Event<MouseData>| {
                viewport().handle_mouse_move(&e, padding, &mut last_mouse_cell);
            },
            oncontextmenu: move |e: Event<MouseData>| e.prevent_default(),
            onwheel: move |e: Event<WheelData>| {
                if (terminal.alt)() || (terminal.copy_mode)() || (terminal.mouse)() {
                    e.prevent_default();
                    viewport().handle_wheel(&e, padding, &mut wheel_accum);
                }
            },
            onscroll: move |e: Event<ScrollData>| {
                if !((terminal.alt)() || (terminal.copy_mode)() || (terminal.mouse)()) {
                    viewport().handle_scroll(
                        &e,
                        padding,
                        (terminal.total_rows)(),
                        (terminal.first_row)(),
                        terminal.rows.read().len() as u32,
                        &mut following,
                        &mut last_scroll_req,
                    );
                }
            },
            TerminalSurfaceBody {
                rows: terminal.rows,
                total_rows: terminal.total_rows,
                screen_rows: terminal.screen_rows,
                cols: terminal.cols,
                cursor: terminal.cursor,
                selection: terminal.selection,
                copy_mode: terminal.copy_mode,
                service_error: terminal.service_error,
                loading: terminal.loading,
                prompt_draft: terminal.prompt_draft,
                viewport,
                padding,
                cursor_style,
                highlight_open,
                highlight_query,
            }
        }
    }
}

struct TerminalExcerpt<'a>(&'a BTreeMap<u32, TerminalRowState>);

impl TerminalExcerpt<'_> {
    fn row_text(row: &TerminalRowState) -> String {
        let mut text = String::new();
        for span in &row.line.spans {
            text.push_str(&span.text);
        }
        text
    }

    fn extract(
        &self,
        selection: Option<TermSelectionRange>,
        history: u32,
        pattern: &str,
    ) -> String {
        let mut lines = Vec::new();
        for (doc_row, row) in self.0 {
            let line = Self::row_text(row).trim_end().to_string();
            if line.is_empty() {
                continue;
            }
            if let Some(range) = selection {
                let Some(screen_row) = doc_row.checked_sub(history) else {
                    continue;
                };
                let low = u32::from(range.start_row.min(range.end_row));
                let high = u32::from(range.start_row.max(range.end_row));
                if screen_row < low || screen_row > high {
                    continue;
                }
            }
            lines.push(line);
        }
        let trimmed = pattern.trim();
        if selection.is_none()
            && !trimmed.is_empty()
            && let Ok(regex) = RegexBuilder::new(trimmed).case_insensitive(true).build()
        {
            lines.retain(|line| regex.is_match(line));
        }
        let start = lines.len().saturating_sub(40);
        lines[start..].join("\n")
    }
}

#[component]
fn TerminalSurfaceBody(
    rows: Memo<BTreeMap<u32, TerminalRowState>>,
    total_rows: Memo<u32>,
    screen_rows: Memo<u16>,
    cols: Memo<u16>,
    cursor: Memo<Option<TermCursor>>,
    selection: Memo<Option<TermSelectionRange>>,
    copy_mode: Memo<bool>,
    service_error: Memo<String>,
    loading: Memo<Option<(String, String)>>,
    prompt_draft: Memo<(String, bool)>,
    mut viewport: Signal<Viewport>,
    padding: f64,
    cursor_style: vmux_api::terminal::CursorStyle,
    highlight_open: bool,
    highlight_query: String,
) -> Element {
    let (_, ch) = viewport().cell;
    let client_h = viewport().client.1;
    let content_h = total_rows() as f64 * ch;
    let bottom_pad = if ch > 0.0 && content_h + 2.0 * padding > client_h {
        BottomPadding::aligned(client_h as f32, padding as f32, ch as f32).pixels() as f64
    } else {
        0.0
    };
    let spacer_h = content_h + bottom_pad;
    let measure_text = vec!["X".repeat(Viewport::MEASURE_COLS); Viewport::MEASURE_ROWS].join("\n");
    let base_rows = rows();
    let history = total_rows().saturating_sub(u32::from(screen_rows()));
    let service_error = service_error.read().clone();
    let loading = loading.read().clone();
    let pattern_text = highlight_query;
    let compiled_regex = if pattern_text.trim().is_empty() {
        Ok(None)
    } else {
        RegexBuilder::new(pattern_text.trim())
            .case_insensitive(true)
            .build()
            .map(Some)
    };
    let regex_invalid = compiled_regex.is_err();
    let active_regex = compiled_regex.ok().flatten();
    let matched_count = active_regex.as_ref().map_or(0usize, |re| {
        base_rows
            .values()
            .filter(|row| re.is_match(&TerminalExcerpt::row_text(row)))
            .count()
    });
    let snippet_for_button =
        TerminalExcerpt(&base_rows).extract(selection(), history, &pattern_text);
    let escape_query = pattern_text.clone();

    rsx! {
        if highlight_open || selection().is_some() {
            div {
                class: "sticky right-2 top-2 z-20 ml-auto mr-2 flex w-fit max-w-full flex-wrap items-center gap-1.5 rounded-md border border-border bg-surface-elevated/95 px-2 py-1 font-sans text-xs text-foreground shadow-sm",
                onmousedown: move |event: MouseEvent| event.stop_propagation(),
                onkeydown: move |event: KeyboardEvent| {
                    event.stop_propagation();
                    if event.key() == Key::Escape {
                        let _ = send(&TerminalHighlightRequest {
                            open: false,
                            query: escape_query.clone(),
                        });
                    }
                },
                Input {
                    value: pattern_text.clone(),
                    size: InputSize::Sm,
                    placeholder: translate("logs-regex-placeholder"),
                    oninput: move |event: FormEvent| {
                        let _ = send(&TerminalHighlightRequest {
                            open: highlight_open,
                            query: event.value(),
                        });
                    },
                }
                if !pattern_text.trim().is_empty() {
                    if regex_invalid {
                        Badge { {translate("logs-regex-invalid")} }
                    } else {
                        Badge { "{matched_count}" }
                    }
                }
                Button {
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Xs,
                    disabled: snippet_for_button.is_empty(),
                    onclick: move |event: MouseEvent| {
                        event.stop_propagation();
                        let _ = send(&PromptRequest {
                            text: format!(
                                "Investigate this terminal output:\n```\n{snippet_for_button}\n```"
                            ),
                            target_url: None,
                            attachments: Vec::new(),
                        });
                    },
                    {translate("logs-send-to-session")}
                }
                if highlight_open {
                    Button {
                        variant: ButtonVariant::Ghost,
                        size: ButtonSize::Xs,
                        onclick: move |event: MouseEvent| {
                            event.stop_propagation();
                            let _ = send(&TerminalHighlightRequest {
                                open: false,
                                query: String::new(),
                            });
                        },
                        "×"
                    }
                }
            }
        }
        if copy_mode() {
            if let Some(cursor) = cursor() {
                div {
                    class: "absolute right-2 top-1 z-10 rounded bg-term-fg px-1 text-xs text-term-bg",
                    "[{cursor.row.saturating_add(1)}/{base_rows.len().max(1)}]"
                }
            }
        }
        if !service_error.is_empty() {
            div {
                class: "absolute inset-0 z-50 flex items-center justify-center bg-black/60",
                div {
                    class: "rounded-md border border-ansi-1 bg-term-bg px-4 py-2 text-sm text-ansi-1",
                    "{service_error}"
                }
            }
        }
        if let Some((label, segment)) = loading {
            {
                let (draft_text, draft_skipped) = prompt_draft.read().clone();
                rsx! {
                    TerminalLoadingOverlay {
                        label,
                        segment,
                        draft_text,
                        draft_skipped,
                    }
                }
            }
        }
        span {
            class: "invisible absolute left-0 top-0 whitespace-pre [font:inherit]",
            onresize: move |e: Event<ResizeData>| {
                if let Ok(size) = e.get_border_box_size() {
                    viewport.write().cell_measured((
                        size.width / Viewport::MEASURE_COLS as f64,
                        size.height / Viewport::MEASURE_ROWS as f64,
                    ));
                }
            },
            {measure_text}
        }
        div {
            style: "padding:{padding}px;",
            div {
                class: "relative",
                style: "height:{spacer_h}px;",
                for (doc_row, row) in base_rows.iter() {
                    {
                        let row_hit = active_regex
                            .as_ref()
                            .is_some_and(|re| re.is_match(&TerminalExcerpt::row_text(row)));
                        let row_class = if row_hit {
                            "absolute inset-x-0 top-[var(--terminal-row-top)] bg-warning/20"
                        } else {
                            "absolute inset-x-0 top-[var(--terminal-row-top)]"
                        };
                        rsx! {
                            div {
                                key: "{doc_row}",
                                class: "{row_class}",
                                style: "--terminal-row-top:{*doc_row as f64 * ch}px;",
                                TerminalRow {
                                    doc_row: *doc_row,
                                    history,
                                    row: row.clone(),
                                    selection,
                                    cols,
                                    cursor_style,
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn TerminalLoadingOverlay(
    label: String,
    segment: String,
    draft_text: String,
    draft_skipped: bool,
) -> Element {
    let accent = AgentAccent::for_agent(&segment);
    let display_label = if segment == "terminal" {
        translate("command-terminal")
    } else {
        label
    };
    let favicon_url = FaviconSource::agent(&segment).unwrap_or_default();
    let words = vec![display_label.to_uppercase()];
    let composing = !draft_skipped && !draft_text.is_empty();
    rsx! {
        div {
            class: "pointer-events-none absolute inset-0 z-40 overflow-hidden bg-term-bg",
            MatrixRain { accent_rgb: accent.rain_rgb.to_string(), words }
            div {
                class: "relative z-10 flex h-full w-full items-center justify-center",
                div {
                    class: "flex items-center gap-3 rounded-lg bg-background/85 px-5 py-4 backdrop-blur-md",
                    div {
                        class: "flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-foreground/[0.06] ring-1 ring-inset ring-foreground/10",
                        Favicon {
                            favicon_url: "".to_string(),
                            url: favicon_url,
                            class: "h-5 w-5 shrink-0 rounded object-contain".to_string(),
                            globe_class: "h-5 w-5 text-muted-foreground".to_string(),
                        }
                    }
                    div {
                        div { class: "text-sm font-semibold {accent.accent_text}", "{display_label}" }
                        if composing {
                            div {
                                class: "mt-0.5 w-80 whitespace-pre-wrap break-words font-mono text-sm text-foreground",
                                "{draft_text}"
                                span { class: "ml-px inline-block h-3.5 w-1.5 align-middle animate-pulse {accent.accent_bg}" }
                            }
                            div {
                                class: "mt-1 text-[10px] text-muted-foreground/70",
                                {translate("terminal-runs-when-ready")}
                            }
                        } else if draft_skipped {
                            div {
                                class: "flex items-center gap-1.5 text-xs text-muted-foreground",
                                span { class: "font-mono", {format!("> {}", translate("terminal-booting"))} }
                                span { class: "inline-block h-3.5 w-2 animate-pulse {accent.accent_bg}" }
                            }
                        } else {
                            div {
                                class: "mt-0.5",
                                PromptGhost {
                                    accent_bg: accent.accent_bg.to_string(),
                                    terminal: true,
                                }
                            }
                            div {
                                class: "mt-1 text-[10px] text-muted-foreground/70",
                                {translate("terminal-type-command")}
                            }
                        }
                    }
                }
            }
        }
    }
}

#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_tui_dom::prelude::*;
use vmux_tui_dom::theme::ThemeStore;
use vmux_ui::hooks::send;

use crate::event::{DiffKind, DiffLine, GitDiffNextRequest, GitHunkRequest};
use crate::state::GitPanel;
use crate::ui::state::GitPageState;

#[component]
pub(super) fn DiffPane() -> Element {
    let state = use_context::<GitPageState>();
    let viewport = state.diff.viewport.read().clone();
    let loading = *state.diff.loading.read();
    let controller = state.controller.read();
    let snap = state.snapshot.read();
    let repo_root = snap
        .repository
        .as_ref()
        .map(|repo| repo.repo_root.clone())
        .unwrap_or_default();
    let selected_path = controller.selected_abs_path.clone();
    let selected_bytes = controller.selected_path_bytes.clone();
    let editable_hunks = controller.focused_panel == GitPanel::Files && !selected_path.is_empty();
    let mut scroll = use_signal(|| (0u64, 0usize));

    if loading && viewport.is_none() {
        return rsx! {
            View {
                flex_grow: 1.0,
                height: Val::Percent(100.0),
                MatrixRain {}
            }
        };
    }

    let Some(viewport) = viewport else {
        return rsx! {
            View {
                flex_grow: 1.0,
                height: Val::Percent(100.0),
                padding: EdgeInsets::all(1),
                Text { text: "—".to_string(), fg: Color::Ansi(8), dim: true }
            }
        };
    };

    if !viewport.error.is_empty() {
        return rsx! {
            View {
                flex_grow: 1.0,
                height: Val::Percent(100.0),
                padding: EdgeInsets::all(1),
                Text { text: viewport.error, fg: Color::Rgb(240, 110, 110) }
            }
        };
    }

    let total = viewport.lines.len();
    let generation = viewport.generation;
    let revision = viewport.revision;
    let has_more = viewport.has_more;
    let lines = viewport.lines;
    let (saved_gen, saved_offset) = scroll();
    let offset = if saved_gen == generation {
        saved_offset.min(total.saturating_sub(1))
    } else {
        0
    };

    rsx! {
        VirtualList {
            total,
            viewport_rows: 26,
            scroll_offset: offset,
            on_wheel: move |wheel: ScrollWheelEvent| {
                let (saved_gen, saved_offset) = *scroll.peek();
                let current = if saved_gen == generation {
                    saved_offset.min(total.saturating_sub(1))
                } else {
                    0
                };
                if wheel.delta_y > 0 {
                    let next = (current + 3).min(total.saturating_sub(1));
                    scroll.set((generation, next));
                    if has_more && next + 10 >= total {
                        let _ = send(&GitDiffNextRequest { generation, revision });
                    }
                } else {
                    scroll.set((generation, current.saturating_sub(3)));
                }
            },
            render_item: Callback::new(move |idx: usize| {
                let line = lines[idx].clone();
                let show_hunk_controls = editable_hunks
                    && line.hunk.is_some()
                    && (idx == 0 || lines[idx - 1].hunk != line.hunk);
                rsx! {
                    DiffLineRow {
                        line,
                        show_hunk_controls,
                        repo_root: repo_root.clone(),
                        path: selected_path.clone(),
                        path_bytes: selected_bytes.clone(),
                    }
                }
            }),
        }
    }
}

#[component]
fn DiffLineRow(
    line: DiffLine,
    show_hunk_controls: bool,
    repo_root: String,
    path: String,
    path_bytes: Vec<u8>,
) -> Element {
    let preset = ThemeStore::load();
    let is_light = preset.is_light();
    let p = preset.palette();
    let (prefix, row_bg, sign_fg) = if is_light {
        match line.kind {
            DiffKind::Add => ("+", Color::Rgb(226, 246, 231), Color::from(p.green)),
            DiffKind::Remove => ("-", Color::Rgb(253, 232, 232), Color::from(p.red)),
            DiffKind::Staged => ("+", Color::Rgb(218, 242, 236), Color::from(p.green)),
            DiffKind::Hunk => ("@", Color::Rgb(227, 238, 252), Color::from(p.primary)),
            DiffKind::Context => (" ", Color::Reset, Color::from(p.muted)),
        }
    } else {
        match line.kind {
            DiffKind::Add => ("+", Color::Rgb(20, 48, 28), Color::Rgb(120, 220, 140)),
            DiffKind::Remove => ("-", Color::Rgb(56, 22, 26), Color::Rgb(240, 120, 120)),
            DiffKind::Staged => ("+", Color::Rgb(24, 52, 40), Color::Rgb(110, 210, 180)),
            DiffKind::Hunk => ("@", Color::Rgb(30, 42, 68), Color::Rgb(125, 180, 250)),
            DiffKind::Context => (" ", Color::Reset, Color::Ansi(8)),
        }
    };
    let old_label = line
        .old_no
        .map(|n| format!("{n:>3}"))
        .unwrap_or_else(|| "   ".to_string());
    let new_label = line
        .new_no
        .map(|n| format!("{n:>3}"))
        .unwrap_or_else(|| "   ".to_string());
    let hunk_id = line.hunk;
    let is_hunk = line.kind == DiffKind::Hunk;

    rsx! {
        View {
            direction: FlexDirection::Row,
            width: Val::Percent(100.0),
            bg: row_bg,
            Text {
                text: format!("{old_label} {new_label} {prefix}"),
                fg: sign_fg,
                bg: row_bg,
                dim: line.kind == DiffKind::Context,
            }
            for span in line.spans {
                {
                    let span_fg = if is_hunk && is_light {
                        Color::from(p.primary)
                    } else {
                        let rgb = if is_light { span.light_fg } else { span.dark_fg };
                        Color::Rgb(rgb[0], rgb[1], rgb[2])
                    };
                    rsx! {
                        Text {
                            text: span.text,
                            fg: span_fg,
                            bg: row_bg,
                            bold: span.bold || is_hunk,
                            italic: span.italic,
                            wrap: TextWrap::None,
                        }
                    }
                }
            }
            if show_hunk_controls && is_hunk && let Some(hunk) = hunk_id {
                HunkControls { repo_root, path, path_bytes, hunk }
            }
        }
    }
}

#[component]
fn HunkControls(repo_root: String, path: String, path_bytes: Vec<u8>, hunk: u32) -> Element {
    let accept_root = repo_root.clone();
    let accept_path = path.clone();
    let accept_bytes = path_bytes.clone();
    let p = ThemeStore::load().palette();
    let stage_fg = Color::from(p.green);
    let revert_fg = Color::from(p.red);
    rsx! {
        View {
            direction: FlexDirection::Row,
            padding: EdgeInsets::xy(1, 0),
            column_gap: 1,
            View {
                on_mouse: move |mouse: TuiMouseEvent| {
                    if matches!(mouse.kind, TuiMouseKind::Down(TuiMouseButton::Left)) {
                        let _ = send(&GitHunkRequest {
                            repo_root: accept_root.clone(),
                            path: accept_path.clone(),
                            path_bytes: accept_bytes.clone(),
                            hunk,
                            accept: true,
                        });
                    }
                },
                Text { text: "[+stage]".to_string(), fg: stage_fg, bold: true }
            }
            View {
                on_mouse: move |mouse: TuiMouseEvent| {
                    if matches!(mouse.kind, TuiMouseKind::Down(TuiMouseButton::Left)) {
                        let _ = send(&GitHunkRequest {
                            repo_root: repo_root.clone(),
                            path: path.clone(),
                            path_bytes: path_bytes.clone(),
                            hunk,
                            accept: false,
                        });
                    }
                },
                Text { text: "[-revert]".to_string(), fg: revert_fg, bold: true }
            }
        }
    }
}

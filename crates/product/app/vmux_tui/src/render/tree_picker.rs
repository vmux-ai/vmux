use std::fmt::Write as _;

use bevy_ecs::prelude::Entity;

use crate::theme::Theme;
use crate::world::{FindWindowEntry, Rect, TreeEntry, TreeEntryKind};

use super::SanitizedTerminalText;

pub(super) struct TabBarBadges {
    pub(super) zoomed: bool,
    pub(super) synchronized: bool,
    pub(super) theme: Theme,
}

impl From<TabBarBadges> for String {
    fn from(badges: TabBarBadges) -> Self {
        let p = badges.theme.palette();
        let mut out = Self::new();
        if badges.zoomed {
            out.push(' ');
            out.push_str(&badges.theme.fg_bg_bold(p.bg, p.gold, " ZOOM "));
        }
        if badges.synchronized {
            out.push(' ');
            out.push_str(&badges.theme.fg_bg_bold(p.bg, p.primary, " SYNC "));
        }
        out
    }
}

pub(super) struct OverlayFrameCanvas<'a> {
    pub(super) out: &'a mut String,
    pub(super) theme: Theme,
}

pub(super) type DrawDisplayPanesFn<'a> = Box<dyn FnOnce(&[Entity], &[(Entity, Rect, bool)]) + 'a>;

impl<'a> From<OverlayFrameCanvas<'a>> for DrawDisplayPanesFn<'a> {
    fn from(canvas: OverlayFrameCanvas<'a>) -> Self {
        Box::new(move |pane_ids, panes| {
            let p = canvas.theme.palette();
            for (index, &pane_entity) in pane_ids.iter().enumerate() {
                let Some(&(_, rect, focused)) =
                    panes.iter().find(|(pane, _, _)| *pane == pane_entity)
                else {
                    continue;
                };
                if rect.w < 5 || rect.h < 3 {
                    continue;
                }
                let label = format!(" [ {index} ] ");
                let label_w = Theme::display_width(&label) as u16;
                let cx = rect.x + rect.w.saturating_sub(label_w) / 2;
                let cy = rect.y + rect.h / 2;
                let bg = if focused { p.gold } else { p.primary };
                let styled = canvas.theme.fg_bg_bold(p.bg, bg, &label);
                let _ = write!(canvas.out, "\x1b[{cy};{cx}H{styled}\x1b[0m");
            }
        })
    }
}

pub(super) type DrawRenameTabFn<'a> = Box<dyn FnOnce(Rect, &str) + 'a>;

impl<'a> From<OverlayFrameCanvas<'a>> for DrawRenameTabFn<'a> {
    fn from(canvas: OverlayFrameCanvas<'a>) -> Self {
        Box::new(move |ws, draft| {
            if ws.w < 12 || ws.h < 4 {
                return;
            }
            let max_w = ws.w.saturating_sub(2).max(10);
            let box_w = ws.w.saturating_sub(4).clamp(36, 56).min(max_w);
            let box_h = 4u16.min(ws.h);
            let bx = ws.x + ws.w.saturating_sub(box_w) / 2;
            let by = ws.y + ws.h.saturating_sub(box_h) / 2;
            let inner = usize::from(box_w.saturating_sub(2));
            let p = canvas.theme.palette();
            let border = canvas.theme.fg_bg(p.primary, p.header, "│");
            let right_x = bx + inner as u16 + 1;
            let title = Theme::truncate_ellipsis(" Rename Tab ", inner.saturating_sub(1));
            let fill = inner.saturating_sub(1 + Theme::display_width(&title));
            let _ = write!(
                canvas.out,
                "\x1b[{by};{bx}H{}{}{}",
                canvas.theme.fg_bg(p.primary, p.header, "╭─"),
                canvas.theme.fg_bg_bold(p.fg, p.header, &title),
                canvas
                    .theme
                    .fg_bg(p.primary, p.header, &format!("{}╮", "─".repeat(fill)))
            );
            let clean = String::from(SanitizedTerminalText(draft));
            let input_row = canvas.theme.header_row(
                &format!(" {} {clean}█", canvas.theme.primary("Name:")),
                inner,
            );
            let _ = write!(
                canvas.out,
                "\x1b[{};{bx}H{border}{input_row}\x1b[{};{right_x}H{border}",
                by + 1,
                by + 1
            );
            let footer = canvas
                .theme
                .header_row(&canvas.theme.muted(" ↵ apply · esc cancel"), inner);
            let _ = write!(
                canvas.out,
                "\x1b[{};{bx}H{border}{footer}\x1b[{};{right_x}H{border}",
                by + 2,
                by + 2
            );
            let bottom_y = by + box_h.saturating_sub(1);
            let _ = write!(
                canvas.out,
                "\x1b[{bottom_y};{bx}H{}",
                canvas
                    .theme
                    .fg_bg(p.primary, p.header, &format!("╰{}╯", "─".repeat(inner)))
            );
        })
    }
}

struct TreeEntryLabel<'a> {
    entry: &'a TreeEntry,
    selected: bool,
    theme: Theme,
}

impl From<TreeEntryLabel<'_>> for String {
    fn from(label: TreeEntryLabel<'_>) -> Self {
        let cursor = if label.selected {
            label.theme.primary("›")
        } else {
            " ".into()
        };
        let dot = if label.entry.active {
            label.theme.primary("●")
        } else {
            label.theme.muted("○")
        };
        let clean_label = String::from(SanitizedTerminalText(&label.entry.label));
        let clean_detail = String::from(SanitizedTerminalText(&label.entry.detail));
        let title = if label.selected {
            label.theme.bold(&clean_label)
        } else {
            label.theme.text(&clean_label)
        };
        let prefix = match label.entry.kind {
            TreeEntryKind::Space { collapsed, .. } => {
                if collapsed {
                    "▸ "
                } else {
                    "▾ "
                }
            }
            TreeEntryKind::Tab { collapsed, .. } => {
                if collapsed {
                    "  ▸ "
                } else {
                    "  ▾ "
                }
            }
            TreeEntryKind::Pane { .. } => "    • ",
        };
        format!(
            " {cursor} {prefix}{dot} {title}  {}",
            label.theme.muted(&clean_detail)
        )
    }
}

pub(super) struct TreePickerCanvas<'a> {
    pub(super) out: &'a mut String,
    pub(super) ws: Rect,
    pub(super) theme: Theme,
    pub(super) selected: usize,
    pub(super) entries: &'a [TreeEntry],
}

impl From<TreePickerCanvas<'_>> for () {
    fn from(canvas: TreePickerCanvas<'_>) -> Self {
        let TreePickerCanvas {
            out,
            ws,
            theme,
            selected,
            entries,
        } = canvas;
        if ws.w < 12 || ws.h < 6 {
            return;
        }
        let max_w = ws.w.saturating_sub(2).max(10);
        let box_w = ws.w.saturating_sub(4).clamp(44, 78).min(max_w);
        let selected_preview = entries
            .get(selected)
            .map(|entry| entry.preview.as_slice())
            .unwrap_or(&[]);
        let preview_rows =
            u16::from(!selected_preview.is_empty()) * (selected_preview.len().min(3) as u16 + 1);
        let list_len = entries.len().clamp(1, 12) as u16;
        let box_h = (list_len + preview_rows + 4).min(ws.h);
        let bx = ws.x + ws.w.saturating_sub(box_w) / 2;
        let by = ws.y + ws.h.saturating_sub(box_h) / 2;
        let inner = usize::from(box_w.saturating_sub(2));
        let p = theme.palette();
        let border = theme.fg_bg(p.primary, p.header, "│");
        let right_x = bx + inner as u16 + 1;
        let title = Theme::truncate_ellipsis(" Choose Tree ", inner.saturating_sub(1));
        let fill = inner.saturating_sub(1 + Theme::display_width(&title));
        let _ = write!(
            out,
            "\x1b[{by};{bx}H{}{}{}",
            theme.fg_bg(p.primary, p.header, "╭─"),
            theme.fg_bg_bold(p.fg, p.header, &title),
            theme.fg_bg(p.primary, p.header, &format!("{}╮", "─".repeat(fill)))
        );
        let list_cap = usize::from(box_h.saturating_sub(4 + preview_rows)).max(1);
        let start = selected.saturating_sub(list_cap / 2);
        for row_idx in 0..list_cap {
            let content = match entries.get(start + row_idx) {
                Some(entry) => {
                    let is_sel = start + row_idx == selected;
                    let line = String::from(TreeEntryLabel {
                        entry,
                        selected: is_sel,
                        theme,
                    });
                    if is_sel {
                        theme.surface_row(&line, inner)
                    } else {
                        theme.header_row(&line, inner)
                    }
                }
                None => theme.header_row("", inner),
            };
            let y = by + 1 + row_idx as u16;
            let _ = write!(
                out,
                "\x1b[{y};{bx}H{border}{content}\x1b[{y};{right_x}H{border}"
            );
        }
        if preview_rows > 0 {
            let sep_y = by + 1 + list_cap as u16;
            let sep = theme.fg_bg(p.primary, p.header, &format!("├{}┤", "─".repeat(inner)));
            let _ = write!(out, "\x1b[{sep_y};{bx}H{sep}");
            for (i, line) in selected_preview.iter().take(3).enumerate() {
                let clean = String::from(SanitizedTerminalText(line));
                let row = theme.header_row(&format!(" {}", theme.muted(&clean)), inner);
                let y = sep_y + 1 + i as u16;
                let _ = write!(
                    out,
                    "\x1b[{y};{bx}H{border}{row}\x1b[{y};{right_x}H{border}"
                );
            }
        }
        let footer = theme.header_row(
            &theme.muted(" ↑↓ move · ←→ collapse/expand · ↵ jump · esc"),
            inner,
        );
        let footer_y = by + box_h.saturating_sub(2);
        let _ = write!(
            out,
            "\x1b[{footer_y};{bx}H{border}{footer}\x1b[{footer_y};{right_x}H{border}"
        );
        let bottom_y = by + box_h.saturating_sub(1);
        let _ = write!(
            out,
            "\x1b[{bottom_y};{bx}H{}",
            theme.fg_bg(p.primary, p.header, &format!("╰{}╯", "─".repeat(inner)))
        );
    }
}

pub(super) struct FindWindowCanvas<'a> {
    pub(super) out: &'a mut String,
    pub(super) ws: Rect,
    pub(super) theme: Theme,
    pub(super) query: &'a str,
    pub(super) selected: usize,
    pub(super) entries: &'a [FindWindowEntry],
}

impl From<FindWindowCanvas<'_>> for () {
    fn from(canvas: FindWindowCanvas<'_>) -> Self {
        let FindWindowCanvas {
            out,
            ws,
            theme,
            query,
            selected,
            entries,
        } = canvas;
        if ws.w < 12 || ws.h < 6 {
            return;
        }
        let max_w = ws.w.saturating_sub(2).max(10);
        let box_w = ws.w.saturating_sub(4).clamp(44, 78).min(max_w);
        let list_len = entries.len().clamp(1, 10) as u16;
        let box_h = (list_len + 5).min(ws.h);
        let bx = ws.x + ws.w.saturating_sub(box_w) / 2;
        let by = ws.y + ws.h.saturating_sub(box_h) / 2;
        let inner = usize::from(box_w.saturating_sub(2));
        let p = theme.palette();
        let border = theme.fg_bg(p.primary, p.header, "│");
        let right_x = bx + inner as u16 + 1;
        let title = Theme::truncate_ellipsis(" Find Window ", inner.saturating_sub(1));
        let fill = inner.saturating_sub(1 + Theme::display_width(&title));
        let _ = write!(
            out,
            "\x1b[{by};{bx}H{}{}{}",
            theme.fg_bg(p.primary, p.header, "╭─"),
            theme.fg_bg_bold(p.fg, p.header, &title),
            theme.fg_bg(p.primary, p.header, &format!("{}╮", "─".repeat(fill)))
        );
        let clean_query = String::from(SanitizedTerminalText(query));
        let query_row = theme.header_row(&format!(" {} {clean_query}█", theme.primary("/")), inner);
        let _ = write!(
            out,
            "\x1b[{};{bx}H{border}{query_row}\x1b[{};{right_x}H{border}",
            by + 1,
            by + 1
        );
        let list_cap = usize::from(box_h.saturating_sub(4)).max(1);
        let start = selected.saturating_sub(list_cap / 2);
        for row_idx in 0..list_cap {
            let content = match entries.get(start + row_idx) {
                Some(entry) => {
                    let is_sel = start + row_idx == selected;
                    let cursor = if is_sel {
                        theme.primary("›")
                    } else {
                        " ".into()
                    };
                    let clean_title = String::from(SanitizedTerminalText(&entry.title));
                    let clean_tab = String::from(SanitizedTerminalText(&entry.tab_name));
                    let clean_space = String::from(SanitizedTerminalText(&entry.space_name));
                    let clean_detail = String::from(SanitizedTerminalText(&entry.detail));
                    let title = if is_sel {
                        theme.bold(&clean_title)
                    } else {
                        theme.text(&clean_title)
                    };
                    let raw = format!(
                        " {cursor} {title}  {}",
                        theme.muted(&format!("{clean_space} › {clean_tab} · {clean_detail}"))
                    );
                    if is_sel {
                        theme.surface_row(&raw, inner)
                    } else {
                        theme.header_row(&raw, inner)
                    }
                }
                None if row_idx == 0 => {
                    theme.header_row(&theme.muted(" No matching tabs or panes"), inner)
                }
                None => theme.header_row("", inner),
            };
            let y = by + 2 + row_idx as u16;
            let _ = write!(
                out,
                "\x1b[{y};{bx}H{border}{content}\x1b[{y};{right_x}H{border}"
            );
        }
        let footer = theme.header_row(
            &theme.muted(" type to filter · ↑↓ move · ↵ jump · esc"),
            inner,
        );
        let footer_y = by + box_h.saturating_sub(2);
        let _ = write!(
            out,
            "\x1b[{footer_y};{bx}H{border}{footer}\x1b[{footer_y};{right_x}H{border}"
        );
        let bottom_y = by + box_h.saturating_sub(1);
        let _ = write!(
            out,
            "\x1b[{bottom_y};{bx}H{}",
            theme.fg_bg(p.primary, p.header, &format!("╰{}╯", "─".repeat(inner)))
        );
    }
}

#[cfg(test)]
mod tests {
    use bevy_ecs::prelude::Entity;
    use vmux_layout::state::LayoutUiState;

    use super::*;
    use crate::render::frame::{FrameCanvas, FrameOverlays, FramePowerOverlays};
    use crate::theme::{BarPosition, ThemePreset};
    use crate::world::PaneView;

    #[test]
    fn frame_renders_sync_badge_and_display_panes_indices() {
        let pane_a = Entity::from_bits(10);
        let pane_b = Entity::from_bits(11);
        let panes = [
            PaneView {
                pane: pane_a,
                terminal: None,
                title: "A".into(),
                url: "vmux://terminal/".into(),
                rect: Rect {
                    x: 1,
                    y: 2,
                    w: 40,
                    h: 20,
                },
                focused: true,
                viewport: None,
                scroll_top: None,
            },
            PaneView {
                pane: pane_b,
                terminal: None,
                title: "B".into(),
                url: "vmux://terminal/".into(),
                rect: Rect {
                    x: 42,
                    y: 2,
                    w: 40,
                    h: 20,
                },
                focused: false,
                viewport: None,
                scroll_top: None,
            },
        ];
        let power = FramePowerOverlays {
            synchronized: true,
            display_panes: Some(vec![pane_a, pane_b]),
            ..Default::default()
        };
        let (frame, _) = FrameCanvas {
            cols: 100,
            rows: 24,
        }
        .build(
            (&LayoutUiState::default(), &panes, &[]),
            (BarPosition::Top, None, false, &[]),
            (ThemePreset::Nord, None, false),
            (false, false, false),
            FrameOverlays {
                power,
                ..Default::default()
            },
        );
        assert!(frame.contains("SYNC"));
        assert!(frame.contains("[ 0 ]"));
        assert!(frame.contains("[ 1 ]"));
    }

    #[test]
    fn tree_picker_and_find_window_render_hierarchy_and_preview() {
        let ws = Rect {
            x: 1,
            y: 2,
            w: 80,
            h: 20,
        };
        let theme = Theme::new(ThemePreset::Nord, false);
        let entries = vec![
            TreeEntry {
                kind: TreeEntryKind::Space {
                    space: Entity::from_bits(1),
                    tab_count: 1,
                    collapsed: false,
                },
                label: "work".into(),
                detail: "1 tabs".into(),
                active: true,
                preview: Vec::new(),
            },
            TreeEntry {
                kind: TreeEntryKind::Pane {
                    space: Entity::from_bits(1),
                    tab: Entity::from_bits(2),
                    pane: Entity::from_bits(3),
                },
                label: "cargo test".into(),
                detail: "/repo".into(),
                active: true,
                preview: vec!["test result: ok.".into()],
            },
        ];
        let mut tree_out = String::new();
        () = <()>::from(TreePickerCanvas {
            out: &mut tree_out,
            ws,
            theme,
            selected: 1,
            entries: &entries,
        });
        assert!(tree_out.contains("Choose Tree"));
        assert!(tree_out.contains("cargo test"));
        assert!(tree_out.contains("test result: ok."));

        let mut find_out = String::new();
        let find_entries = [FindWindowEntry {
            space: Entity::from_bits(1),
            tab: Entity::from_bits(2),
            pane: Entity::from_bits(3),
            space_name: "work".into(),
            tab_name: "Build".into(),
            title: "cargo".into(),
            detail: "/repo".into(),
            active: true,
        }];
        () = <()>::from(FindWindowCanvas {
            out: &mut find_out,
            ws,
            theme,
            query: "build",
            selected: 0,
            entries: &find_entries,
        });
        assert!(find_out.contains("Find Window"));
        assert!(find_out.contains("Build"));
        assert!(find_out.contains("build"));

        let mut rename_out = String::new();
        DrawRenameTabFn::from(OverlayFrameCanvas {
            out: &mut rename_out,
            theme,
        })(ws, "Backend");
        assert!(rename_out.contains("Rename Tab"));
        assert!(rename_out.contains("Backend"));
    }
}

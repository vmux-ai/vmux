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

impl TabBarBadges {
    pub(super) fn tab_suffix(self) -> String {
        let p = self.theme.palette();
        let mut out = String::new();
        if self.zoomed {
            out.push(' ');
            out.push_str(&self.theme.fg_bg_bold(p.bg, p.gold, " ZOOM "));
        }
        if self.synchronized {
            out.push(' ');
            out.push_str(&self.theme.fg_bg_bold(p.bg, p.primary, " SYNC "));
        }
        out
    }

    pub(super) fn status_badge(pane_idx: usize, pane_count: usize, synchronized: bool) -> String {
        if synchronized {
            format!(" SYNC {pane_idx}/{pane_count} ")
        } else {
            format!(" {pane_idx}/{pane_count} ")
        }
    }
}

pub(super) struct OverlayFrameCanvas<'a> {
    pub(super) out: &'a mut String,
    pub(super) theme: Theme,
}

impl OverlayFrameCanvas<'_> {
    pub(super) fn draw_display_panes(
        &mut self,
        pane_ids: &[Entity],
        panes: &[(Entity, Rect, bool)],
    ) {
        let p = self.theme.palette();
        for (index, &pane_entity) in pane_ids.iter().enumerate() {
            let Some(&(_, rect, focused)) = panes.iter().find(|(pane, _, _)| *pane == pane_entity)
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
            let styled = self.theme.fg_bg_bold(p.bg, bg, &label);
            let _ = write!(self.out, "\x1b[{cy};{cx}H{styled}\x1b[0m");
        }
    }

    pub(super) fn draw_rename_tab(&mut self, ws: Rect, draft: &str) {
        if ws.w < 12 || ws.h < 4 {
            return;
        }
        let max_w = ws.w.saturating_sub(2).max(10);
        let box_w = ws.w.saturating_sub(4).clamp(36, 56).min(max_w);
        let box_h = 4u16.min(ws.h);
        let bx = ws.x + ws.w.saturating_sub(box_w) / 2;
        let by = ws.y + ws.h.saturating_sub(box_h) / 2;
        let inner = usize::from(box_w.saturating_sub(2));
        let p = self.theme.palette();
        let border = self.theme.fg_bg(p.primary, p.header, "│");
        let right_x = bx + inner as u16 + 1;
        let title = Theme::truncate_ellipsis(" Rename Tab ", inner.saturating_sub(1));
        let fill = inner.saturating_sub(1 + Theme::display_width(&title));
        let _ = write!(
            self.out,
            "\x1b[{by};{bx}H{}{}{}",
            self.theme.fg_bg(p.primary, p.header, "╭─"),
            self.theme.fg_bg_bold(p.fg, p.header, &title),
            self.theme
                .fg_bg(p.primary, p.header, &format!("{}╮", "─".repeat(fill)))
        );
        let clean = SanitizedTerminalText(draft).clean();
        let input_row = self
            .theme
            .header_row(&format!(" {} {clean}█", self.theme.primary("Name:")), inner);
        let _ = write!(
            self.out,
            "\x1b[{};{bx}H{border}{input_row}\x1b[{};{right_x}H{border}",
            by + 1,
            by + 1
        );
        let footer = self
            .theme
            .header_row(&self.theme.muted(" ↵ apply · esc cancel"), inner);
        let _ = write!(
            self.out,
            "\x1b[{};{bx}H{border}{footer}\x1b[{};{right_x}H{border}",
            by + 2,
            by + 2
        );
        let bottom_y = by + box_h.saturating_sub(1);
        let _ = write!(
            self.out,
            "\x1b[{bottom_y};{bx}H{}",
            self.theme
                .fg_bg(p.primary, p.header, &format!("╰{}╯", "─".repeat(inner)))
        );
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
        let clean_label = SanitizedTerminalText(&label.entry.label).clean();
        let clean_detail = SanitizedTerminalText(&label.entry.detail).clean();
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
}

impl TreePickerCanvas<'_> {
    pub(super) fn draw(&mut self, selected: usize, entries: &[TreeEntry]) {
        if self.ws.w < 12 || self.ws.h < 6 {
            return;
        }
        let max_w = self.ws.w.saturating_sub(2).max(10);
        let box_w = self.ws.w.saturating_sub(4).clamp(44, 78).min(max_w);
        let selected_preview = entries
            .get(selected)
            .map(|entry| entry.preview.as_slice())
            .unwrap_or(&[]);
        let preview_rows =
            u16::from(!selected_preview.is_empty()) * (selected_preview.len().min(3) as u16 + 1);
        let list_len = entries.len().clamp(1, 12) as u16;
        let box_h = (list_len + preview_rows + 4).min(self.ws.h);
        let bx = self.ws.x + self.ws.w.saturating_sub(box_w) / 2;
        let by = self.ws.y + self.ws.h.saturating_sub(box_h) / 2;
        let inner = usize::from(box_w.saturating_sub(2));
        let p = self.theme.palette();
        let border = self.theme.fg_bg(p.primary, p.header, "│");
        let right_x = bx + inner as u16 + 1;
        let title = Theme::truncate_ellipsis(" Choose Tree ", inner.saturating_sub(1));
        let fill = inner.saturating_sub(1 + Theme::display_width(&title));
        let _ = write!(
            self.out,
            "\x1b[{by};{bx}H{}{}{}",
            self.theme.fg_bg(p.primary, p.header, "╭─"),
            self.theme.fg_bg_bold(p.fg, p.header, &title),
            self.theme
                .fg_bg(p.primary, p.header, &format!("{}╮", "─".repeat(fill)))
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
                        theme: self.theme,
                    });
                    if is_sel {
                        self.theme.surface_row(&line, inner)
                    } else {
                        self.theme.header_row(&line, inner)
                    }
                }
                None => self.theme.header_row("", inner),
            };
            let y = by + 1 + row_idx as u16;
            let _ = write!(
                self.out,
                "\x1b[{y};{bx}H{border}{content}\x1b[{y};{right_x}H{border}"
            );
        }
        if preview_rows > 0 {
            let sep_y = by + 1 + list_cap as u16;
            let sep = self
                .theme
                .fg_bg(p.primary, p.header, &format!("├{}┤", "─".repeat(inner)));
            let _ = write!(self.out, "\x1b[{sep_y};{bx}H{sep}");
            for (i, line) in selected_preview.iter().take(3).enumerate() {
                let clean = SanitizedTerminalText(line).clean();
                let row = self
                    .theme
                    .header_row(&format!(" {}", self.theme.muted(&clean)), inner);
                let y = sep_y + 1 + i as u16;
                let _ = write!(
                    self.out,
                    "\x1b[{y};{bx}H{border}{row}\x1b[{y};{right_x}H{border}"
                );
            }
        }
        let footer = self.theme.header_row(
            &self
                .theme
                .muted(" ↑↓ move · ←→ collapse/expand · ↵ jump · esc"),
            inner,
        );
        let footer_y = by + box_h.saturating_sub(2);
        let _ = write!(
            self.out,
            "\x1b[{footer_y};{bx}H{border}{footer}\x1b[{footer_y};{right_x}H{border}"
        );
        let bottom_y = by + box_h.saturating_sub(1);
        let _ = write!(
            self.out,
            "\x1b[{bottom_y};{bx}H{}",
            self.theme
                .fg_bg(p.primary, p.header, &format!("╰{}╯", "─".repeat(inner)))
        );
    }
}

pub(super) struct FindWindowCanvas<'a> {
    pub(super) out: &'a mut String,
    pub(super) ws: Rect,
    pub(super) theme: Theme,
}

impl FindWindowCanvas<'_> {
    pub(super) fn draw(&mut self, query: &str, selected: usize, entries: &[FindWindowEntry]) {
        if self.ws.w < 12 || self.ws.h < 6 {
            return;
        }
        let max_w = self.ws.w.saturating_sub(2).max(10);
        let box_w = self.ws.w.saturating_sub(4).clamp(44, 78).min(max_w);
        let list_len = entries.len().clamp(1, 10) as u16;
        let box_h = (list_len + 5).min(self.ws.h);
        let bx = self.ws.x + self.ws.w.saturating_sub(box_w) / 2;
        let by = self.ws.y + self.ws.h.saturating_sub(box_h) / 2;
        let inner = usize::from(box_w.saturating_sub(2));
        let p = self.theme.palette();
        let border = self.theme.fg_bg(p.primary, p.header, "│");
        let right_x = bx + inner as u16 + 1;
        let title = Theme::truncate_ellipsis(" Find Window ", inner.saturating_sub(1));
        let fill = inner.saturating_sub(1 + Theme::display_width(&title));
        let _ = write!(
            self.out,
            "\x1b[{by};{bx}H{}{}{}",
            self.theme.fg_bg(p.primary, p.header, "╭─"),
            self.theme.fg_bg_bold(p.fg, p.header, &title),
            self.theme
                .fg_bg(p.primary, p.header, &format!("{}╮", "─".repeat(fill)))
        );
        let clean_query = SanitizedTerminalText(query).clean();
        let query_row = self.theme.header_row(
            &format!(" {} {clean_query}█", self.theme.primary("/")),
            inner,
        );
        let _ = write!(
            self.out,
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
                        self.theme.primary("›")
                    } else {
                        " ".into()
                    };
                    let clean_title = SanitizedTerminalText(&entry.title).clean();
                    let clean_tab = SanitizedTerminalText(&entry.tab_name).clean();
                    let clean_space = SanitizedTerminalText(&entry.space_name).clean();
                    let clean_detail = SanitizedTerminalText(&entry.detail).clean();
                    let title = if is_sel {
                        self.theme.bold(&clean_title)
                    } else {
                        self.theme.text(&clean_title)
                    };
                    let raw = format!(
                        " {cursor} {title}  {}",
                        self.theme
                            .muted(&format!("{clean_space} › {clean_tab} · {clean_detail}"))
                    );
                    if is_sel {
                        self.theme.surface_row(&raw, inner)
                    } else {
                        self.theme.header_row(&raw, inner)
                    }
                }
                None if row_idx == 0 => self
                    .theme
                    .header_row(&self.theme.muted(" No matching tabs or panes"), inner),
                None => self.theme.header_row("", inner),
            };
            let y = by + 2 + row_idx as u16;
            let _ = write!(
                self.out,
                "\x1b[{y};{bx}H{border}{content}\x1b[{y};{right_x}H{border}"
            );
        }
        let footer = self.theme.header_row(
            &self.theme.muted(" type to filter · ↑↓ move · ↵ jump · esc"),
            inner,
        );
        let footer_y = by + box_h.saturating_sub(2);
        let _ = write!(
            self.out,
            "\x1b[{footer_y};{bx}H{border}{footer}\x1b[{footer_y};{right_x}H{border}"
        );
        let bottom_y = by + box_h.saturating_sub(1);
        let _ = write!(
            self.out,
            "\x1b[{bottom_y};{bx}H{}",
            self.theme
                .fg_bg(p.primary, p.header, &format!("╰{}╯", "─".repeat(inner)))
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
        TreePickerCanvas {
            out: &mut tree_out,
            ws,
            theme,
        }
        .draw(1, &entries);
        assert!(tree_out.contains("Choose Tree"));
        assert!(tree_out.contains("cargo test"));
        assert!(tree_out.contains("test result: ok."));

        let mut find_out = String::new();
        FindWindowCanvas {
            out: &mut find_out,
            ws,
            theme,
        }
        .draw(
            "build",
            0,
            &[FindWindowEntry {
                space: Entity::from_bits(1),
                tab: Entity::from_bits(2),
                pane: Entity::from_bits(3),
                space_name: "work".into(),
                tab_name: "Build".into(),
                title: "cargo".into(),
                detail: "/repo".into(),
                active: true,
            }],
        );
        assert!(find_out.contains("Find Window"));
        assert!(find_out.contains("Build"));
        assert!(find_out.contains("build"));

        let mut rename_out = String::new();
        OverlayFrameCanvas {
            out: &mut rename_out,
            theme,
        }
        .draw_rename_tab(ws, "Backend");
        assert!(rename_out.contains("Rename Tab"));
        assert!(rename_out.contains("Backend"));
    }
}

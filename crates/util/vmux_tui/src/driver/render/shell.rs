use std::fmt::Write as _;

use bevy::prelude::Entity;
use vmux_layout::state::LayoutUiState;

use crate::render::{HitMap, RenderedFrame};
use crate::theme::Theme;
use crate::world::{PaneView, Rect};

impl RenderedFrame {
    pub(super) fn draw_sidebar(
        out: &mut String,
        rect: Rect,
        ui: &LayoutUiState,
        dragging: bool,
        theme: Theme,
        hits: &mut HitMap,
    ) {
        hits.sidebar_x_end = rect.x + rect.w.saturating_sub(1);
        let inner = usize::from(rect.w);
        let active_space = ui
            .side_sheet
            .as_ref()
            .and_then(|sheet| sheet.active_space.as_ref())
            .or_else(|| ui.spaces.spaces.iter().find(|space| space.is_active))
            .map(|space| space.name.as_str())
            .unwrap_or("vmux");
        let mut rows = Vec::new();
        hits.sidebar_space_header_row = Some(rect.y);
        rows.push(theme.surface_row(
            &format!(
                " {} {} {}",
                theme.primary("●"),
                theme.bold(active_space),
                theme.muted("▾")
            ),
            inner,
        ));
        Self::push_active_session(&mut rows, rect.y, ui, inner, theme, hits);
        Self::push_sidebar_panes(&mut rows, rect.y, ui, inner, theme, hits);
        let settings_row = rect.h.saturating_sub(1);
        let files_row = rect.h.saturating_sub(2);
        hits.sidebar_settings_row = Some(rect.y + settings_row);
        if rect.h >= 4 {
            hits.sidebar_files_row = Some(rect.y + files_row);
        }
        let files_label = format!(" ⌕ Files     {}", theme.muted("^be"));
        let settings_label = format!(" ⚙ Settings  {}", theme.muted("^b,"));
        let p = theme.palette();
        let edge_color = if dragging {
            p.gold
        } else {
            p.bg.lift(p.fg, 20)
        };
        let drag_edge = Some(theme.fg_bg(edge_color, p.header, "│"));
        for row_idx in 0..rect.h {
            let y = rect.y + row_idx;
            let raw = if row_idx == settings_row {
                settings_label.as_str()
            } else if rect.h >= 4 && row_idx == files_row {
                files_label.as_str()
            } else {
                rows.get(usize::from(row_idx))
                    .map(String::as_str)
                    .unwrap_or("")
            };
            let line = theme.panel_row(raw, inner);
            let _ = write!(out, "\x1b[{y};{}H{line}", rect.x);
            if let Some(edge) = &drag_edge {
                let _ = write!(out, "\x1b[{y};{}H{edge}", hits.sidebar_x_end);
            }
        }
    }

    fn push_active_session(
        rows: &mut Vec<String>,
        base_y: u16,
        ui: &LayoutUiState,
        inner: usize,
        theme: Theme,
        hits: &mut HitMap,
    ) {
        if let Some(session) = &ui.active_session {
            let title = if session
                .task
                .as_ref()
                .is_some_and(|task| !task.name.trim().is_empty())
            {
                session.task.as_ref().unwrap().name.as_str()
            } else if !session.page.title.trim().is_empty() {
                session.page.title.as_str()
            } else {
                session.page.url.as_str()
            };
            let fitted_title = Theme::short_title(title, inner.saturating_sub(3));
            rows.push(format!("  {}", theme.bold(&fitted_title)));
            if !session.page.url.is_empty() {
                let fitted_url = Theme::fit_title(&session.page.url, inner.saturating_sub(3));
                rows.push(format!("  {}", theme.muted(&fitted_url)));
            }
        }
        Self::push_sidebar_projects(rows, base_y, ui, inner, theme, hits);
    }

    fn push_sidebar_panes(
        rows: &mut Vec<String>,
        base_y: u16,
        ui: &LayoutUiState,
        inner: usize,
        theme: Theme,
        hits: &mut HitMap,
    ) {
        let Some(sheet) = &ui.side_sheet else {
            return;
        };
        if sheet.panes.is_empty() {
            return;
        }
        rows.push(String::new());
        for (index, pane) in sheet.panes.iter().enumerate() {
            let header_y = base_y + rows.len() as u16;
            hits.sidebar_pane_rows
                .push((header_y, Entity::from_bits(pane.id)));
            let header = format!(" Pane {}", index + 1);
            if pane.is_active {
                rows.push(theme.bold(&header));
            } else {
                rows.push(theme.muted(&header));
            }
            for stack in &pane.stacks {
                let row_y = base_y + rows.len() as u16;
                hits.sidebar_pane_rows
                    .push((row_y, Entity::from_bits(pane.id)));
                let active = pane.is_active && stack.is_active;
                let fitted_title = Theme::short_title(&stack.title, inner.saturating_sub(4));
                if active {
                    let label = format!("{} {}", theme.primary("▍"), theme.bold(&fitted_title));
                    rows.push(theme.surface_row(&label, inner));
                } else {
                    let label = format!("  {}", theme.muted(&fitted_title));
                    rows.push(label);
                }
            }
        }
    }

    fn push_sidebar_projects(
        rows: &mut Vec<String>,
        base_y: u16,
        ui: &LayoutUiState,
        inner: usize,
        theme: Theme,
        hits: &mut HitMap,
    ) {
        let active_project = ui
            .active_session
            .as_ref()
            .and_then(|session| session.project.as_ref());
        let mut items: Vec<(&str, &str, &str, bool)> = Vec::new();
        if let Some(project) = active_project {
            let active_path = project.root.path.as_str();
            for choice in &project.choices {
                let label = if !choice.label.is_empty() {
                    choice.label.as_str()
                } else {
                    choice.display_path.as_str()
                };
                let is_active = choice.is_active || choice.path == active_path;
                let branch = if is_active {
                    project.branch.as_str()
                } else {
                    choice.branch.as_str()
                };
                items.push((choice.path.as_str(), label, branch, is_active));
            }
            if items.is_empty() && !project.root.path.is_empty() {
                let label = if !project.root.label.is_empty() {
                    project.root.label.as_str()
                } else {
                    project.root.display_path.as_str()
                };
                items.push((
                    project.root.path.as_str(),
                    label,
                    project.branch.as_str(),
                    true,
                ));
            }
        }
        if items.is_empty() {
            for project in &ui.projects.projects {
                if project.depth != 0
                    || project.missing
                    || project.kind != vmux_api::space::ProjectRowKind::Project
                {
                    continue;
                }
                let label = if !project.label.is_empty() {
                    project.label.as_str()
                } else {
                    project.display_path.as_str()
                };
                items.push((
                    project.path.as_str(),
                    label,
                    project.branch.as_str(),
                    project.is_active,
                ));
            }
        }
        rows.push(String::new());
        for (path, label, branch, is_active) in items.into_iter().take(8) {
            let row_y = base_y + rows.len() as u16;
            hits.sidebar_project_rows.push((row_y, path.to_owned()));
            let dot = if is_active {
                theme.primary("●")
            } else {
                theme.muted("○")
            };
            let branch_text = if !branch.is_empty() {
                format!(" {}", theme.muted(branch))
            } else {
                String::new()
            };
            let line = format!(" {dot} {label}{branch_text}");
            if is_active {
                rows.push(theme.surface_row(&theme.bold(&line), inner));
            } else {
                rows.push(theme.muted(&line));
            }
        }
        let add_y = base_y + rows.len() as u16;
        hits.sidebar_add_project_row = Some(add_y);
        rows.push(theme.muted(" + Add project"));
    }

    pub(super) fn draw_tab_bar(
        out: &mut String,
        rect: Rect,
        ui: &LayoutUiState,
        zoomed: bool,
        theme: Theme,
        hits: &mut HitMap,
    ) {
        hits.tab_row = Some(rect.y);
        let p = theme.palette();
        let width = usize::from(rect.w);
        let mut cursor_x = rect.x;
        let mut parts = Vec::new();
        if let Some(strip) = &ui.tab_strip {
            for (index, row) in strip.tabs.iter().enumerate() {
                let short = Theme::short_title(&row.display_title, 22);
                let label = format!(" {} {short} ", index + 1);
                let w = Theme::display_width(&label) as u16;
                hits.tab_ranges
                    .push((cursor_x, cursor_x + w, row.tab.id.clone()));
                if row.tab.is_active {
                    parts.push(format!(
                        "{}{}",
                        theme.fg_bg_bold(p.fg, p.bg, &label),
                        theme.fg_bg(p.bg, p.header, "\u{e0b0}")
                    ));
                    cursor_x = cursor_x.saturating_add(w + 1);
                } else {
                    parts.push(theme.fg_bg(p.muted, p.header, &label));
                    cursor_x = cursor_x.saturating_add(w);
                }
            }
        }
        hits.new_tab_range = Some((cursor_x, cursor_x.saturating_add(3)));
        let zoom = if zoomed {
            format!(" {}", theme.fg_bg_bold(p.bg, p.gold, " ZOOM "))
        } else {
            String::new()
        };
        let line = theme.header_row(
            &format!("{}{}{zoom}", parts.join(""), theme.muted(" + ")),
            width,
        );
        let _ = write!(out, "\x1b[{};{}H{line}", rect.y, rect.x);
    }

    pub(super) fn draw_status_bar(
        out: &mut String,
        rect: Rect,
        ui: &LayoutUiState,
        panes: &[PaneView],
        leader: bool,
        theme: Theme,
    ) {
        let p = theme.palette();
        let width = usize::from(rect.w);
        let active_space = ui
            .side_sheet
            .as_ref()
            .and_then(|sheet| sheet.active_space.as_ref())
            .or_else(|| ui.spaces.spaces.iter().find(|space| space.is_active))
            .map(|space| space.name.as_str())
            .unwrap_or("vmux");
        let (mode_bg, mode_label) = if leader {
            (p.gold, " LEADER ".to_owned())
        } else {
            (p.primary, format!(" ● {active_space} "))
        };
        let seg1 = format!(
            "{}{}",
            theme.fg_bg_bold(p.bg, mode_bg, &mode_label),
            theme.fg_bg(mode_bg, p.surface, "\u{e0b0}")
        );
        let mid_text = if leader {
            " , settings · e files · %/\" split · s space · z zoom · b zen · u bar · g gap · t theme · q quit "
                .to_owned()
        } else {
            let raw_url = panes
                .iter()
                .find(|pane| pane.focused)
                .map(|pane| pane.url.as_str())
                .unwrap_or("vmux://terminal/");
            format!(" {raw_url} ")
        };
        let seg2 = format!(
            "{}{}",
            theme.fg_bg(p.fg, p.surface, &mid_text),
            theme.fg_bg(p.surface, p.header, "\u{e0b0}")
        );
        let pane_count = panes.len().max(1);
        let pane_idx = panes
            .iter()
            .position(|pane| pane.focused)
            .map(|i| i + 1)
            .unwrap_or(1);
        let right = format!(
            "{}{}",
            theme.fg_bg(p.surface, p.header, "\u{e0b2}"),
            theme.fg_bg(p.fg, p.surface, &format!(" {pane_idx}/{pane_count} "))
        );
        let right_w = Theme::display_width(&right);
        let left_budget = width.saturating_sub(right_w);
        let left = Theme::truncate_ellipsis(&format!("{seg1}{seg2}"), left_budget);
        let pad = left_budget.saturating_sub(Theme::display_width(&left));
        let line = theme.header_row(&format!("{left}{}{right}", " ".repeat(pad)), width);
        let _ = write!(out, "\x1b[{};{}H{line}", rect.y, rect.x);
    }

    pub(super) fn draw_leader_overlay(out: &mut String, cols: u16, rows: u16, theme: Theme) {
        let text = format!(
            " {}  {}",
            theme.fg_bold(theme.palette().gold, "leader"),
            theme.text(", settings · e files · % vsplit · \" hsplit · s spaces · z zoom · b zen · u bar · g gap · t theme · x close · q quit")
        );
        let line = theme.header_row(&text, usize::from(cols));
        let _ = write!(out, "\x1b[{rows};1H{line}");
    }

    pub(super) fn draw_space_switcher(
        out: &mut String,
        ws: Rect,
        ui: &LayoutUiState,
        selected: usize,
        theme: Theme,
    ) {
        if ws.w < 6 || ws.h < 4 {
            return;
        }
        let spaces = &ui.spaces.spaces;
        let max_w = ws.w.saturating_sub(2).max(4);
        let box_w = ws.w.saturating_sub(4).clamp(32, 58).min(max_w);
        let list_len = spaces.len().clamp(1, 10) as u16;
        let box_h = (list_len + 4).min(ws.h);
        let bx = ws.x + ws.w.saturating_sub(box_w) / 2;
        let by = ws.y + ws.h.saturating_sub(box_h) / 2;
        let inner = usize::from(box_w.saturating_sub(2));
        let p = theme.palette();
        let title = " Spaces ";
        let fill = inner.saturating_sub(1 + title.len());
        let _ = write!(
            out,
            "\x1b[{by};{bx}H{}{}{}",
            theme.fg_bg(p.primary, p.header, "╭─"),
            theme.fg_bg_bold(p.fg, p.header, title),
            theme.fg_bg(p.primary, p.header, &format!("{}╮", "─".repeat(fill)))
        );
        let max_items = usize::from(box_h.saturating_sub(4)).max(1);
        let start = selected.saturating_sub(max_items / 2);
        for row_idx in 0..box_h.saturating_sub(2) {
            let y = by + 1 + row_idx;
            let content = if row_idx == box_h.saturating_sub(3) {
                theme.header_row(
                    &theme.muted(" ↑↓/Ctrl+n/p move · ↵ switch · esc close"),
                    inner,
                )
            } else if let Some(space) = spaces.get(start + usize::from(row_idx)) {
                let is_sel = start + usize::from(row_idx) == selected;
                let dot = if space.is_active {
                    theme.primary("●")
                } else {
                    theme.muted("○")
                };
                let cursor = if is_sel {
                    theme.primary("›")
                } else {
                    " ".into()
                };
                let label = if is_sel {
                    theme.bold(&space.name)
                } else {
                    theme.text(&space.name)
                };
                let raw = format!(
                    " {cursor} {dot} {label}  {}",
                    theme.muted(&space.startup_dir)
                );
                if is_sel {
                    theme.surface_row(&raw, inner)
                } else {
                    theme.header_row(&raw, inner)
                }
            } else {
                theme.header_row("", inner)
            };
            let right_x = bx + box_w.saturating_sub(1);
            let _ = write!(
                out,
                "\x1b[{y};{bx}H{}{content}\x1b[{y};{right_x}H{}",
                theme.fg_bg(p.primary, p.header, "│"),
                theme.fg_bg(p.primary, p.header, "│")
            );
        }
        let bottom_y = by + box_h.saturating_sub(1);
        let _ = write!(
            out,
            "\x1b[{bottom_y};{bx}H{}",
            theme.fg_bg(p.primary, p.header, &format!("╰{}╯", "─".repeat(inner)))
        );
    }
}

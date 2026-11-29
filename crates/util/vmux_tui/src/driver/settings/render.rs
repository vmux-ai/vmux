use std::fmt::Write as _;

use vmux_setting::state::SettingsUiState;

use crate::render::HitMap;
use crate::settings::{FocusColumn, SettingsModal, SettingsRow};
use crate::theme::{Theme, ThemePreset};
use crate::world::Rect;

impl SettingsModal {
    pub fn draw(
        &self,
        out: &mut String,
        ws: Rect,
        state: &SettingsUiState,
        theme: Theme,
        hits: &mut HitMap,
    ) {
        if ws.w < 24 || ws.h < 8 {
            return;
        }
        let box_w = ws.w.saturating_sub(4).clamp(44, 96).min(ws.w);
        let box_h = ws.h.saturating_sub(2).clamp(12, 32).min(ws.h);
        let bx = ws.x + ws.w.saturating_sub(box_w) / 2;
        let by = ws.y + ws.h.saturating_sub(box_h) / 2;
        let modal_rect = Rect {
            x: bx,
            y: by,
            w: box_w,
            h: box_h,
        };
        hits.settings_modal_rect = Some(modal_rect);
        let inner_w = usize::from(box_w.saturating_sub(2));
        let side_w = if inner_w >= 52 {
            (inner_w * 26 / 100).clamp(16, 22)
        } else {
            0
        };
        let field_w = if side_w > 0 {
            inner_w.saturating_sub(side_w + 1)
        } else {
            inner_w
        };
        hits.settings_split_x = bx + 1 + side_w as u16;
        let body_h = usize::from(box_h.saturating_sub(4)).max(1);
        let rows = self.current_rows(state);
        let active_section = self
            .section_index
            .min(state.sections.len().saturating_sub(1));
        let active_row = self.row_index.min(rows.len().saturating_sub(1));
        let scroll = self.effective_scroll(active_row, body_h, rows.len());
        self.draw_frame_header(out, modal_rect, inner_w, theme);
        self.draw_body(
            out,
            modal_rect,
            side_w,
            field_w,
            body_h,
            state,
            active_section,
            &rows,
            active_row,
            scroll,
            theme,
            hits,
        );
        self.draw_frame_footer(out, modal_rect, inner_w, &rows, active_row, theme);
    }

    fn effective_scroll(&self, active_row: usize, body_h: usize, total: usize) -> usize {
        if total <= body_h {
            return 0;
        }
        let mut scroll = self.row_scroll.min(total.saturating_sub(body_h));
        if active_row < scroll {
            scroll = active_row;
        } else if active_row >= scroll + body_h {
            scroll = active_row + 1 - body_h;
        }
        scroll
    }

    fn draw_frame_header(&self, out: &mut String, rect: Rect, inner_w: usize, theme: Theme) {
        let p = theme.palette();
        let search_tag = if self.searching {
            format!(" /{}_ ", self.search_query)
        } else if !self.search_query.is_empty() {
            format!(" /{} ", self.search_query)
        } else {
            String::new()
        };
        let right = " Esc close ";
        let title_budget = inner_w.saturating_sub(1 + Theme::display_width(right));
        let title = Theme::truncate_ellipsis(&format!(" ⚙ Settings{search_tag}"), title_budget);
        let used = 1 + Theme::display_width(&title) + Theme::display_width(right);
        let fill = inner_w.saturating_sub(used);
        let _ = write!(
            out,
            "\x1b[{};{}H{}{}{}{}",
            rect.y,
            rect.x,
            theme.fg_bg(p.primary, p.header, "╭─"),
            theme.fg_bg_bold(p.fg, p.header, &title),
            theme.fg_bg(p.primary, p.header, &"─".repeat(fill)),
            theme.fg_bg(p.muted, p.header, &format!("{right}╮"))
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_body(
        &self,
        out: &mut String,
        rect: Rect,
        side_w: usize,
        field_w: usize,
        body_h: usize,
        state: &SettingsUiState,
        active_section: usize,
        rows: &[SettingsRow],
        active_row: usize,
        scroll: usize,
        theme: Theme,
        hits: &mut HitMap,
    ) {
        let p = theme.palette();
        for idx in 0..body_h {
            let y = rect.y + 1 + idx as u16;
            let left = if side_w > 0 {
                if let Some(section) = state.sections.get(idx) {
                    hits.settings_section_rows.push((y, idx));
                    let selected = idx == active_section;
                    let focused = selected && self.focus == FocusColumn::Sections;
                    let name = Theme::fit_title(&section.title, side_w.saturating_sub(3));
                    let text = if selected {
                        format!("{} {}", theme.primary("▍"), theme.bold(&name))
                    } else {
                        format!("  {}", theme.muted(&name))
                    };
                    let col = if focused {
                        theme.surface_row(&text, side_w)
                    } else {
                        theme.header_row(&text, side_w)
                    };
                    format!("{col}{}", theme.fg_bg(p.muted, p.header, "│"))
                } else {
                    format!(
                        "{}{}",
                        theme.header_row("", side_w),
                        theme.fg_bg(p.muted, p.header, "│")
                    )
                }
            } else {
                String::new()
            };
            let row_idx = scroll + idx;
            let right = if let Some(row) = rows.get(row_idx) {
                if row.is_selectable() {
                    hits.settings_field_rows.push((y, row_idx));
                }
                let selected = row_idx == active_row && self.focus == FocusColumn::Fields;
                self.format_row(row, field_w, selected, theme)
            } else {
                theme.header_row("", field_w)
            };
            let right_x = rect.x + rect.w.saturating_sub(1);
            let _ = write!(
                out,
                "\x1b[{y};{}H{}{left}{right}\x1b[{y};{right_x}H{}",
                rect.x,
                theme.fg_bg(p.primary, p.header, "│"),
                theme.fg_bg(p.primary, p.header, "│")
            );
        }
    }

    fn format_row(&self, row: &SettingsRow, width: usize, selected: bool, theme: Theme) -> String {
        let p = theme.palette();
        let raw = if let SettingsRow::Heading { label } = row {
            format!("  {}", theme.fg_bold(p.primary, label))
        } else {
            let adjusting = selected && self.adjusting;
            let cursor = if adjusting {
                theme.fg_bold(p.gold, "◆")
            } else if selected {
                theme.primary("›")
            } else {
                " ".into()
            };
            let label = Self::row_label(row);
            let left_prefix = format!(" {cursor} {label}");
            let label_budget = (width * 36 / 100)
                .clamp(10, 24)
                .min(width.saturating_sub(6));
            let left_w = Theme::display_width(&left_prefix).min(label_budget);
            let right_budget = width.saturating_sub(left_w + 3).max(4);
            let badge = self.row_badge(row, right_budget, adjusting, theme);
            Self::split_line(&left_prefix, &badge, label_budget, width, theme, selected)
        };
        if selected {
            theme.surface_row(&raw, width)
        } else {
            theme.header_row(&raw, width)
        }
    }

    fn row_label(row: &SettingsRow) -> &str {
        match row {
            SettingsRow::Heading { label }
            | SettingsRow::Toggle { label, .. }
            | SettingsRow::Select { label, .. }
            | SettingsRow::ColorScheme { label, .. }
            | SettingsRow::Number { label, .. }
            | SettingsRow::Text { label, .. }
            | SettingsRow::ReadOnly { label, .. } => label.as_str(),
            SettingsRow::Binding { command, .. } => command.as_str(),
        }
    }

    pub(super) fn format_number(value: &str, integer: bool) -> String {
        if integer {
            return value.to_owned();
        }
        let Ok(parsed) = value.trim().parse::<f64>() else {
            return value.to_owned();
        };
        let rounded = (parsed * 100.0).round() / 100.0;
        let text = format!("{rounded:.2}");
        let trimmed = text.trim_end_matches('0').trim_end_matches('.');
        if trimmed.is_empty() {
            "0".to_owned()
        } else {
            trimmed.to_owned()
        }
    }

    fn row_badge(&self, row: &SettingsRow, budget: usize, adjusting: bool, theme: Theme) -> String {
        let p = theme.palette();
        match row {
            SettingsRow::Heading { .. } => String::new(),
            SettingsRow::Toggle { value, .. } => {
                if *value {
                    theme.fg_bold(p.green, "[● On]")
                } else {
                    theme.muted("[○ Off]")
                }
            }
            SettingsRow::Select { value, options, .. } => {
                let display = options
                    .iter()
                    .find(|opt| opt.value == *value)
                    .map(|opt| opt.label.as_str())
                    .unwrap_or(value.as_str());
                let fitted = Theme::truncate_ellipsis(display, budget.saturating_sub(6));
                if adjusting {
                    theme.fg_bg_bold(p.bg, p.gold, &format!(" ◂ {fitted} ▸ "))
                } else {
                    theme.fg_bold(p.cyan, &fitted)
                }
            }
            SettingsRow::ColorScheme { value, .. } => {
                let swatch = ThemePreset::parse(value)
                    .map(|preset| format!("{} ", theme.swatches(preset)))
                    .unwrap_or_default();
                let fitted = Theme::truncate_ellipsis(value, budget.saturating_sub(12));
                if adjusting {
                    format!(
                        "{swatch}{}",
                        theme.fg_bg_bold(p.bg, p.gold, &format!(" ◂ {fitted} ▸ "))
                    )
                } else {
                    format!("{swatch}{}", theme.fg_bold(p.accent, &fitted))
                }
            }
            SettingsRow::Number {
                path,
                value,
                integer,
                ..
            } => {
                let is_editing = self
                    .editing
                    .as_ref()
                    .is_some_and(|(edit_path, _)| edit_path == path);
                let text = if is_editing {
                    self.editing_value(path, value)
                } else {
                    Self::format_number(value, *integer)
                };
                let fitted = Theme::truncate_ellipsis(&text, budget.saturating_sub(6));
                if adjusting {
                    theme.fg_bg_bold(p.bg, p.gold, &format!(" ◂ {fitted} ▸ "))
                } else {
                    theme.fg_bold(p.gold, &fitted)
                }
            }
            SettingsRow::Text {
                path,
                value,
                placeholder,
                ..
            } => {
                let is_editing = self
                    .editing
                    .as_ref()
                    .is_some_and(|(edit_path, _)| edit_path == path);
                let shown = self.editing_value(path, value);
                if shown.is_empty() {
                    let ph = placeholder.as_deref().unwrap_or("(empty)");
                    return theme.muted(&Theme::truncate_ellipsis(ph, budget));
                }
                if !is_editing && Self::is_path_field(path, value) {
                    let fitted = Theme::fit_title(&shown, budget.saturating_sub(2));
                    return format!("{} {}", theme.fg_bold(p.cyan, &fitted), theme.muted("▸"));
                }
                let fitted = if shown.contains('/') {
                    Theme::fit_title(&shown, budget)
                } else {
                    Theme::truncate_ellipsis(&shown, budget)
                };
                theme.fg_bold(p.fg, &fitted)
            }
            SettingsRow::ReadOnly { value, .. } => {
                let fitted = Theme::fit_title(value, budget);
                theme.muted(&fitted)
            }
            SettingsRow::Binding { chord, .. } => {
                let fitted = Theme::truncate_ellipsis(chord, budget);
                theme.fg_bold(p.gold, &fitted)
            }
        }
    }

    fn editing_value(&self, path: &str, fallback: &str) -> String {
        if let Some((edit_path, draft)) = &self.editing
            && edit_path == path
        {
            return format!("{draft}▎");
        }
        fallback.to_owned()
    }

    fn split_line(
        left: &str,
        right: &str,
        label_budget: usize,
        width: usize,
        theme: Theme,
        selected: bool,
    ) -> String {
        let left_fit = Theme::truncate_ellipsis(left, label_budget.min(width));
        let left_w = Theme::display_width(&left_fit);
        let right_budget = width.saturating_sub(left_w + 3).max(1);
        let right_fit = Theme::truncate_ellipsis(right, right_budget);
        let right_w = Theme::display_width(&right_fit);
        let left_styled = if selected {
            theme.bold(&left_fit)
        } else {
            left_fit
        };
        let gap = width.saturating_sub(left_w + right_w + 1);
        format!("{left_styled}{}{right_fit} ", " ".repeat(gap.max(1)))
    }

    fn draw_frame_footer(
        &self,
        out: &mut String,
        rect: Rect,
        inner_w: usize,
        rows: &[SettingsRow],
        active_row: usize,
        theme: Theme,
    ) {
        let p = theme.palette();
        let hint_y = rect.y + rect.h.saturating_sub(3);
        let help_y = rect.y + rect.h.saturating_sub(2);
        let bottom_y = rect.y + rect.h.saturating_sub(1);
        let right_x = rect.x + rect.w.saturating_sub(1);
        let hint = if self.searching {
            "Type to filter sections · Enter done · Esc clear"
        } else if self.editing.is_some() {
            "Editing · Enter save · Ctrl+u clear · Esc cancel"
        } else if self.adjusting {
            if matches!(rows.get(active_row), Some(SettingsRow::Number { .. })) {
                "Adjusting · ←→/hl step · 0-9 type · Enter/Esc done"
            } else {
                "Adjusting · ←→/hl change · Enter/Esc done"
            }
        } else {
            rows.get(active_row)
                .and_then(SettingsRow::hint)
                .unwrap_or("Changes apply live and sync with Vmux Desktop settings")
        };
        let hint_line = theme.header_row(&format!(" {}", theme.muted(hint)), inner_w);
        let help_line = theme.header_row(
            &theme.muted(" Tab/hl pane · ↑↓/jk move · ↵ edit · e type · / search · esc close"),
            inner_w,
        );
        let _ = write!(
            out,
            "\x1b[{hint_y};{}H{}{hint_line}\x1b[{hint_y};{right_x}H{}",
            rect.x,
            theme.fg_bg(p.primary, p.header, "│"),
            theme.fg_bg(p.primary, p.header, "│")
        );
        let _ = write!(
            out,
            "\x1b[{help_y};{}H{}{help_line}\x1b[{help_y};{right_x}H{}",
            rect.x,
            theme.fg_bg(p.primary, p.header, "│"),
            theme.fg_bg(p.primary, p.header, "│")
        );
        let _ = write!(
            out,
            "\x1b[{bottom_y};{}H{}",
            rect.x,
            theme.fg_bg(p.primary, p.header, &format!("╰{}╯", "─".repeat(inner_w)))
        );
    }
}

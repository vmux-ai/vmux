use std::fmt::Write as _;

use crate::render::SanitizedTerminalText;
use crate::theme::Theme;
use crate::world::Rect;

use super::{DirRow, FileNavigator, NavigatorMode};

pub(super) struct NavigatorEntryFormat<'a> {
    pub(super) entry: &'a DirRow,
    pub(super) width: usize,
    pub(super) selected: bool,
    pub(super) show_cursor: bool,
    pub(super) theme: Theme,
}

impl From<NavigatorEntryFormat<'_>> for String {
    fn from(fmt: NavigatorEntryFormat<'_>) -> Self {
        let (entry_name, _, is_dir) = fmt.entry;
        let theme = fmt.theme;
        let suffix = if *is_dir { "/" } else { "" };
        let clean_name = String::from(SanitizedTerminalText(entry_name));
        let name = Theme::truncate_ellipsis(
            &format!("{clean_name}{suffix}"),
            fmt.width.saturating_sub(3),
        );
        let styled = if *is_dir {
            if fmt.selected {
                if theme.color {
                    let rgb = theme.palette().primary;
                    format!("\x1b[1;38;2;{};{};{}m{name}\x1b[0m", rgb.0, rgb.1, rgb.2)
                } else {
                    name.clone()
                }
            } else {
                theme.primary(&name)
            }
        } else if fmt.selected {
            theme.bold(&name)
        } else {
            theme.text(&name)
        };
        let raw = if fmt.selected && fmt.show_cursor {
            format!("{} {styled}", theme.primary("▍"))
        } else {
            format!("  {styled}")
        };
        if fmt.selected {
            theme.surface_row(&raw, fmt.width)
        } else {
            theme.header_row(&raw, fmt.width)
        }
    }
}

pub(super) struct NavigatorFooterCanvas<'a> {
    pub(super) out: &'a mut String,
    pub(super) rect: Rect,
    pub(super) theme: Theme,
    pub(super) nav: &'a FileNavigator,
    pub(super) inner_w: usize,
    pub(super) total: usize,
}

impl From<NavigatorFooterCanvas<'_>> for () {
    fn from(canvas: NavigatorFooterCanvas<'_>) -> Self {
        let theme = canvas.theme;
        let rect = canvas.rect;
        let nav = canvas.nav;
        let inner_w = canvas.inner_w;
        let p = theme.palette();
        let mode_label = match &nav.mode {
            NavigatorMode::Explore => "Files",
            NavigatorMode::PickProject => "Add Project",
            NavigatorMode::PickSettingPath { .. } => "Select Path",
        };
        let clean_filter = String::from(SanitizedTerminalText(&nav.filter));
        let filter_tag = if nav.filtering {
            format!(" /{clean_filter}_")
        } else if !clean_filter.is_empty() {
            format!(" /{clean_filter}")
        } else {
            String::new()
        };
        let right = " Esc close ";
        let path_budget = inner_w
            .saturating_sub(mode_label.len() + filter_tag.len() + right.len() + 8)
            .max(8);
        let dir_raw = nav.current_dir.to_string_lossy();
        let clean_dir = String::from(SanitizedTerminalText(&dir_raw));
        let dir_text = Theme::fit_title(&clean_dir, path_budget);
        let raw_title = format!(" ⌕ {mode_label} · {dir_text}{filter_tag} ");
        let max_title = inner_w.saturating_sub(1 + Theme::display_width(right));
        let title = Theme::truncate_ellipsis(&raw_title, max_title);
        let used = 1 + Theme::display_width(&title) + Theme::display_width(right);
        let fill = inner_w.saturating_sub(used);
        let _ = write!(
            canvas.out,
            "\x1b[{};{}H{}{}{}{}",
            rect.y,
            rect.x,
            theme.fg_bg(p.primary, p.header, "╭─"),
            theme.fg_bg_bold(p.fg, p.header, &title),
            theme.fg_bg(p.primary, p.header, &"─".repeat(fill)),
            theme.fg_bg(p.muted, p.header, &format!("{right}╮"))
        );
    }
}

impl From<&mut NavigatorFooterCanvas<'_>> for () {
    fn from(canvas: &mut NavigatorFooterCanvas<'_>) -> Self {
        let theme = canvas.theme;
        let rect = canvas.rect;
        let nav = canvas.nav;
        let inner_w = canvas.inner_w;
        let total = canvas.total;
        let p = theme.palette();
        let help_y = rect.y + rect.h.saturating_sub(2);
        let bottom_y = rect.y + rect.h.saturating_sub(1);
        let pos = if total == 0 {
            "0/0".to_owned()
        } else {
            format!("{}/{total}", nav.selected + 1)
        };
        let hidden = if nav.show_hidden { "on" } else { "off" };
        let help = if nav.filtering {
            "Type to filter · Enter apply · Esc clear".to_owned()
        } else {
            match &nav.mode {
                NavigatorMode::Explore => {
                    format!(
                        " hjkl/↑↓ move · ↵ open · c cd · p project · . hidden({hidden}) · ~ home · / filter · {pos}"
                    )
                }
                NavigatorMode::PickProject => {
                    format!(
                        " hjkl/↑↓ move · ↵ open · Space/s add project · . hidden({hidden}) · ~ home · / filter · {pos}"
                    )
                }
                NavigatorMode::PickSettingPath { .. } => {
                    format!(
                        " hjkl/↑↓ move · ↵ open/pick · Space/s pick dir · . hidden({hidden}) · ~ home · / filter · {pos}"
                    )
                }
            }
        };
        let right_x = rect.x + rect.w.saturating_sub(1);
        let help_line = theme.header_row(&theme.muted(&help), inner_w);
        let _ = write!(
            canvas.out,
            "\x1b[{help_y};{}H{}{help_line}\x1b[{help_y};{right_x}H{}",
            rect.x,
            theme.fg_bg(p.primary, p.header, "│"),
            theme.fg_bg(p.primary, p.header, "│")
        );
        let _ = write!(
            canvas.out,
            "\x1b[{bottom_y};{}H{}",
            rect.x,
            theme.fg_bg(p.primary, p.header, &format!("╰{}╯", "─".repeat(inner_w)))
        );
    }
}

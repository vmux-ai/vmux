use std::fmt::Write as _;

use crate::render::SanitizedTerminalText;
use crate::theme::Theme;
use crate::world::Rect;

use super::{DirRow, FileNavigator, NavigatorMode};

pub(super) struct NavigatorEntryFormat<'a>(pub(super) &'a DirRow);

impl NavigatorEntryFormat<'_> {
    pub(super) fn format_entry(
        self,
        width: usize,
        selected: bool,
        show_cursor: bool,
        theme: Theme,
    ) -> String {
        let (entry_name, _, is_dir) = self.0;
        let suffix = if *is_dir { "/" } else { "" };
        let clean_name = SanitizedTerminalText(entry_name).clean();
        let name =
            Theme::truncate_ellipsis(&format!("{clean_name}{suffix}"), width.saturating_sub(3));
        let styled = if *is_dir {
            if selected {
                theme.fg_bold(theme.palette().primary, &name)
            } else {
                theme.primary(&name)
            }
        } else if selected {
            theme.bold(&name)
        } else {
            theme.text(&name)
        };
        let raw = if selected && show_cursor {
            format!("{} {styled}", theme.primary("▍"))
        } else {
            format!("  {styled}")
        };
        if selected {
            theme.surface_row(&raw, width)
        } else {
            theme.header_row(&raw, width)
        }
    }
}

pub(super) struct NavigatorFooter<'a>(pub(super) &'a FileNavigator);

impl NavigatorFooter<'_> {
    pub(super) fn draw_footer(
        self,
        out: &mut String,
        rect: Rect,
        inner_w: usize,
        total: usize,
        theme: Theme,
    ) {
        let p = theme.palette();
        let help_y = rect.y + rect.h.saturating_sub(2);
        let bottom_y = rect.y + rect.h.saturating_sub(1);
        let pos = if total == 0 {
            "0/0".to_owned()
        } else {
            format!("{}/{total}", self.0.selected + 1)
        };
        let hidden = if self.0.show_hidden { "on" } else { "off" };
        let help = if self.0.filtering {
            "Type to filter · Enter apply · Esc clear".to_owned()
        } else {
            match &self.0.mode {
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

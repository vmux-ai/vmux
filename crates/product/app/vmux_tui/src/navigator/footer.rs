use std::fmt::Write as _;

use crate::render::SanitizedTerminalText;
use crate::theme::{
    AnsiBold, AnsiFgBg, AnsiFgBgBold, AnsiMuted, AnsiPrimary, AnsiText, DisplayWidth, FittedTitle,
    HeaderRow, SurfaceRow, Theme, TruncatedText,
};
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
        let name = String::from(TruncatedText(
            &format!("{clean_name}{suffix}"),
            fmt.width.saturating_sub(3),
        ));
        let styled = if *is_dir {
            if fmt.selected {
                if theme.color {
                    let rgb = theme.palette.primary;
                    format!("\x1b[1;38;2;{};{};{}m{name}\x1b[0m", rgb.0, rgb.1, rgb.2)
                } else {
                    name.clone()
                }
            } else {
                String::from(AnsiPrimary(theme, &name))
            }
        } else if fmt.selected {
            String::from(AnsiBold(theme, &name))
        } else {
            String::from(AnsiText(theme, &name))
        };
        let raw = if fmt.selected && fmt.show_cursor {
            format!("{} {styled}", String::from(AnsiPrimary(theme, "▍")))
        } else {
            format!("  {styled}")
        };
        if fmt.selected {
            String::from(SurfaceRow(theme, &raw, fmt.width))
        } else {
            String::from(HeaderRow(theme, &raw, fmt.width))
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
        let p = theme.palette;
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
        let dir_text = String::from(FittedTitle(&clean_dir, path_budget));
        let raw_title = format!(" ⌕ {mode_label} · {dir_text}{filter_tag} ");
        let max_title = inner_w.saturating_sub(1 + DisplayWidth::from(right).0);
        let title = String::from(TruncatedText(&raw_title, max_title));
        let used = 1 + DisplayWidth::from(&title).0 + DisplayWidth::from(right).0;
        let fill = inner_w.saturating_sub(used);
        let _ = write!(
            canvas.out,
            "\x1b[{};{}H{}{}{}{}",
            rect.y,
            rect.x,
            String::from(AnsiFgBg(theme, p.primary, p.header, "╭─")),
            String::from(AnsiFgBgBold(theme, p.fg, p.header, &title)),
            String::from(AnsiFgBg(theme, p.primary, p.header, &"─".repeat(fill))),
            String::from(AnsiFgBg(theme, p.muted, p.header, &format!("{right}╮")))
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
        let p = theme.palette;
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
        let help_line = String::from(HeaderRow(
            theme,
            &String::from(AnsiMuted(theme, &help)),
            inner_w,
        ));
        let _ = write!(
            canvas.out,
            "\x1b[{help_y};{}H{}{help_line}\x1b[{help_y};{right_x}H{}",
            rect.x,
            String::from(AnsiFgBg(theme, p.primary, p.header, "│")),
            String::from(AnsiFgBg(theme, p.primary, p.header, "│"))
        );
        let _ = write!(
            canvas.out,
            "\x1b[{bottom_y};{}H{}",
            rect.x,
            String::from(AnsiFgBg(
                theme,
                p.primary,
                p.header,
                &format!("╰{}╯", "─".repeat(inner_w))
            ))
        );
    }
}

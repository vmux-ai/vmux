use super::{
    CockpitAction, CockpitPanel, CockpitProfile, CockpitProfileOps, CockpitSelection,
    CockpitWorktree, Mascot, TerminalMode, TerminalModeOps, WorktreeFolder,
};
use crate::tui_theme::{TextMeasure, Theme, ThemeFrame, ThemePaneBox, ThemePreset};

pub(super) struct SideSheetPane<'a> {
    pub(super) mode: TerminalMode,
    pub(super) worktrees: &'a [(&'a str, &'a CockpitWorktree)],
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) panel: CockpitPanel,
    pub(super) worktree_index: usize,
}

impl From<SideSheetPane<'_>> for Vec<String> {
    fn from(pane: SideSheetPane<'_>) -> Self {
        let theme = TerminalModeOps(pane.mode).theme();
        let p = theme.palette;
        let focused = pane.panel == CockpitPanel::Spaces;
        let inner = pane.width.saturating_sub(1);
        let surface_row = |text: &str| {
            let trimmed = format!("{:.inner$}", TextMeasure(text));
            let pad = inner.saturating_sub(TextMeasure(&trimmed).display_width());
            if theme.color {
                let bg = format!("\x1b[48;2;{};{};{}m", p.surface.0, p.surface.1, p.surface.2);
                format!(
                    "{bg}{}{}\x1b[0m",
                    trimmed.replace("\x1b[0m", &format!("\x1b[0m{bg}")),
                    " ".repeat(pad)
                )
            } else {
                format!("{trimmed}{}", " ".repeat(pad))
            }
        };
        let mut rows = Vec::new();
        let (space_name, space_meta) = pane
            .worktrees
            .get(pane.worktree_index)
            .map(|(display, wt)| {
                let state = if wt.dirty { "modified" } else { "clean" };
                (
                    *display,
                    format!("{state} · {}", WorktreeFolder::from(*wt).0),
                )
            })
            .unwrap_or(("workspace", "current checkout".into()));
        let header = format!(" {} {}", theme.primary("●"), theme.bold(space_name));
        rows.push(surface_row(&header));
        rows.push(format!("   {}", theme.muted(&space_meta)));
        rows.push(String::new());
        let spaces_head = if focused {
            theme.primary("SPACES")
        } else {
            theme.muted("SPACES")
        };
        rows.push(format!(" {spaces_head}"));
        let max_wt = pane.height.saturating_sub(14).clamp(3, 12);
        let start = pane.worktree_index.saturating_sub(max_wt / 2);
        let end = (start + max_wt).min(pane.worktrees.len());
        for (index, (display, wt)) in pane.worktrees.iter().enumerate().take(end).skip(start) {
            let selected = index == pane.worktree_index;
            let dot = if wt.dirty && theme.color {
                format!("{}●\x1b[0m", p.gold)
            } else if wt.dirty {
                "●".to_owned()
            } else if selected {
                theme.primary("●")
            } else {
                theme.muted("○")
            };
            let suffix = if wt.current {
                format!(" {}", theme.muted("·"))
            } else {
                String::new()
            };
            let name = if selected {
                theme.bold(display)
            } else if theme.color {
                format!("{}{display}\x1b[0m", p.fg)
            } else {
                (*display).to_owned()
            };
            let line = format!(" {dot} {name}{suffix}");
            rows.push(if selected && focused {
                surface_row(&line)
            } else {
                line
            });
        }
        for (heading, glyph, title, target) in [
            ("PANE 1", "▸", "Commands", CockpitPanel::Actions),
            ("PANE 2", "✦", "Appearance", CockpitPanel::Themes),
        ] {
            rows.push(String::new());
            rows.extend(<[String; 2]>::from(SideSheetSection {
                theme,
                inner,
                heading,
                glyph,
                title,
                active: pane.panel == target,
            }));
        }
        Self::from(ThemeFrame {
            theme,
            rows: &rows,
            width: pane.width,
            height: pane.height,
            highlighted_edge: focused,
        })
    }
}

struct SideSheetSection<'a> {
    theme: Theme,
    inner: usize,
    heading: &'a str,
    glyph: &'a str,
    title: &'a str,
    active: bool,
}

impl From<SideSheetSection<'_>> for [String; 2] {
    fn from(section: SideSheetSection<'_>) -> Self {
        let theme = section.theme;
        let head = format!(" {}", theme.muted(section.heading));
        let line = format!(
            " {} {}",
            if section.active {
                theme.primary(section.glyph)
            } else {
                theme.muted(section.glyph)
            },
            if section.active {
                theme.bold(section.title)
            } else {
                theme.muted(section.title)
            }
        );
        let row = if section.active {
            let trimmed = format!("{:.*}", section.inner, TextMeasure(&line));
            let pad = section
                .inner
                .saturating_sub(TextMeasure(&trimmed).display_width());
            if theme.color {
                let c = theme.palette.surface;
                let bg = format!("\x1b[48;2;{};{};{}m", c.0, c.1, c.2);
                format!(
                    "{bg}{}{}\x1b[0m",
                    trimmed.replace("\x1b[0m", &format!("\x1b[0m{bg}")),
                    " ".repeat(pad)
                )
            } else {
                format!("{trimmed}{}", " ".repeat(pad))
            }
        } else {
            line
        };
        [head, row]
    }
}

pub(super) struct SpacesPane<'a> {
    pub(super) mode: TerminalMode,
    pub(super) worktrees: &'a [(&'a str, &'a CockpitWorktree)],
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) panel: CockpitPanel,
    pub(super) worktree_index: usize,
}

impl From<SpacesPane<'_>> for Vec<String> {
    fn from(pane: SpacesPane<'_>) -> Self {
        let theme = TerminalModeOps(pane.mode).theme();
        let p = theme.palette;
        let focused = pane.panel == CockpitPanel::Spaces;
        let inner = pane.width.saturating_sub(2);
        let mut rows = vec![String::new()];
        let max_wt = pane.height.saturating_sub(4).clamp(3, 16);
        let start = pane.worktree_index.saturating_sub(max_wt / 2);
        let end = (start + max_wt).min(pane.worktrees.len());
        for (index, (display, wt)) in pane.worktrees.iter().enumerate().take(end).skip(start) {
            let selected = index == pane.worktree_index;
            let cursor = if selected && focused {
                theme.primary("›")
            } else {
                " ".into()
            };
            let dot = if wt.dirty && theme.color {
                format!("{}●\x1b[0m", p.gold)
            } else if wt.dirty {
                "●".to_owned()
            } else if selected {
                theme.primary("●")
            } else {
                theme.muted("○")
            };
            let suffix = if wt.current {
                format!(" {}", theme.muted("· current"))
            } else {
                format!(" {}", theme.muted(WorktreeFolder::from(*wt).0))
            };
            let name = if selected {
                theme.bold(display)
            } else if theme.color {
                format!("{}{display}\x1b[0m", p.fg)
            } else {
                (*display).to_owned()
            };
            let line = format!(" {cursor} {dot} {name}{suffix}");
            if selected {
                let trimmed = format!("{:.inner$}", TextMeasure(&line));
                let pad = inner.saturating_sub(TextMeasure(&trimmed).display_width());
                if theme.color {
                    let bg = format!("\x1b[48;2;{};{};{}m", p.surface.0, p.surface.1, p.surface.2);
                    rows.push(format!(
                        "{bg}{}{}\x1b[0m",
                        trimmed.replace("\x1b[0m", &format!("\x1b[0m{bg}")),
                        " ".repeat(pad)
                    ));
                } else {
                    rows.push(format!("{trimmed}{}", " ".repeat(pad)));
                }
            } else {
                rows.push(line);
            }
        }
        Self::from(ThemePaneBox {
            theme,
            title: "Spaces",
            badge: "1",
            focused,
            width: pane.width,
            height: pane.height,
            rows: &rows,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct ActionsPane {
    pub(super) mode: TerminalMode,
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) panel: CockpitPanel,
    pub(super) selection: CockpitSelection,
}

impl From<ActionsPane> for Vec<String> {
    fn from(pane: ActionsPane) -> Self {
        let theme = TerminalModeOps(pane.mode).theme();
        let p = theme.palette;
        let focused = pane.panel == CockpitPanel::Actions;
        let inner = pane.width.saturating_sub(2);
        let mut rows = vec![String::new()];
        for (index, item) in CockpitAction::ALL.iter().enumerate() {
            let selected = index == pane.selection.action_index;
            let cursor = if selected && focused {
                theme.primary("›")
            } else {
                " ".into()
            };
            let raw_glyph = match item {
                CockpitAction::Desktop => "▸",
                CockpitAction::Build => "◆",
                CockpitAction::CacheClean => "◇",
                CockpitAction::CacheStatus => "◎",
                CockpitAction::Doctor => "✦",
                CockpitAction::Serve => "◉",
                CockpitAction::ResetLayout => "↺",
                CockpitAction::Quit => "×",
            };
            let glyph = if selected {
                theme.accent(raw_glyph)
            } else {
                theme.muted(raw_glyph)
            };
            let raw_label = item.as_ref();
            let label = if selected {
                theme.bold(raw_label)
            } else if theme.color {
                format!(
                    "\x1b[38;2;{};{};{}m{raw_label}\x1b[0m",
                    p.fg.0, p.fg.1, p.fg.2
                )
            } else {
                raw_label.to_owned()
            };
            let line = format!(" {cursor} {glyph} {label}");
            if selected {
                let trimmed = format!("{:.inner$}", TextMeasure(&line));
                let pad = inner.saturating_sub(TextMeasure(&trimmed).display_width());
                if theme.color {
                    let bg = format!("\x1b[48;2;{};{};{}m", p.surface.0, p.surface.1, p.surface.2);
                    rows.push(format!(
                        "{bg}{}{}\x1b[0m",
                        trimmed.replace("\x1b[0m", &format!("\x1b[0m{bg}")),
                        " ".repeat(pad)
                    ));
                } else {
                    rows.push(format!("{trimmed}{}", " ".repeat(pad)));
                }
            } else {
                rows.push(line);
            }
        }
        rows.push(String::new());
        let subtitle = match CockpitAction::from(pane.selection) {
            CockpitAction::Desktop => "Open desktop app (auto-builds if stale)",
            CockpitAction::Build => "Compile and bundle without launching",
            CockpitAction::CacheClean => "Preview and reclaim unused build caches",
            CockpitAction::CacheStatus => "Inspect free space and compile cache usage",
            CockpitAction::Doctor => "Verify CEF, signing identity, and tools",
            CockpitAction::Serve => "Run website and docs with live reload",
            CockpitAction::ResetLayout => "Reset inactive local layout files",
            CockpitAction::Quit => "Exit back to shell",
        };
        rows.push(format!("   {}", theme.muted(subtitle)));
        Self::from(ThemePaneBox {
            theme,
            title: "Commands",
            badge: "2",
            focused,
            width: pane.width,
            height: pane.height,
            rows: &rows,
        })
    }
}

pub(super) struct InspectorPane<'a> {
    pub(super) mode: TerminalMode,
    pub(super) worktrees: &'a [(&'a str, &'a CockpitWorktree)],
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) panel: CockpitPanel,
    pub(super) selection: CockpitSelection,
    pub(super) profile: CockpitProfile,
    pub(super) frame: usize,
}

impl From<InspectorPane<'_>> for Vec<String> {
    fn from(pane: InspectorPane<'_>) -> Self {
        let theme = TerminalModeOps(pane.mode).theme();
        let (p, focused, inner) = (
            theme.palette,
            pane.panel == CockpitPanel::Themes,
            pane.width.saturating_sub(2),
        );
        let text = |s: &str| match theme.color {
            true => format!("\x1b[38;2;{};{};{}m{s}\x1b[0m", p.fg.0, p.fg.1, p.fg.2),
            false => s.to_owned(),
        };
        let action = CockpitAction::from(pane.selection);
        let selected_wt = pane.worktrees.get(pane.selection.worktree_index);
        let mut cmd = action.to_string();
        if action != CockpitAction::Quit {
            if let Some(branch) = selected_wt.and_then(|(_, wt)| wt.branch.as_deref()) {
                let sep = match action {
                    CockpitAction::CacheClean | CockpitAction::CacheStatus => " -b ",
                    _ => " ",
                };
                cmd.push_str(&format!("{sep}{branch}"));
            }
            if action.uses_profile() && pane.profile != CockpitProfile::Dev {
                cmd.push_str(&format!(" -p {}", CockpitProfileOps(pane.profile).as_str()));
            }
        }
        let frames: &[&str] = Mascot::from(action).into();
        let face = theme.accent(frames[(pane.frame / 4) % frames.len()]);
        let mut rows = vec![
            String::new(),
            format!("  {face}  {}", text(action.as_ref())),
            String::new(),
            format!("  {}  {}", theme.muted("$"), theme.primary(&cmd)),
        ];
        if let Some((display, wt)) = selected_wt {
            let status = if wt.dirty {
                if theme.color {
                    format!("{}modified\x1b[0m", p.gold)
                } else {
                    "modified".to_owned()
                }
            } else if theme.color {
                format!("{}clean\x1b[0m", p.green)
            } else {
                "clean".to_owned()
            };
            rows.push(format!(
                "  {}  {}  {status}",
                theme.muted("space"),
                text(display)
            ));
            let dir = theme.muted(WorktreeFolder::from(*wt).0);
            rows.push(format!("  {}  {dir}", theme.muted("dir  ")));
        }
        rows.extend([String::new(), format!("  {}", theme.muted("Themes"))]);
        let avail = pane.height.saturating_sub(rows.len() + 3).clamp(4, 15);
        let start = usize::from(pane.mode.theme).saturating_sub(avail / 2);
        let end = (start + avail).min(ThemePreset::ALL.len());
        let bg = format!("\x1b[48;2;{};{};{}m", p.surface.0, p.surface.1, p.surface.2);
        let reset_bg = format!("\x1b[0m{bg}");
        for preset in ThemePreset::ALL.iter().take(end).skip(start).copied() {
            let selected = preset == pane.mode.theme;
            let cursor = match (selected, focused) {
                (true, true) => theme.primary("›"),
                (true, false) => theme.accent("·"),
                (false, _) => " ".into(),
            };
            let name = match selected {
                true => theme.bold(preset.id()),
                false => theme.muted(preset.id()),
            };
            let line = format!(" {cursor} {}  {name}", Theme::from((preset, theme.color)));
            if selected {
                let trimmed = format!("{:.inner$}", TextMeasure(&line));
                let pad = inner.saturating_sub(TextMeasure(&trimmed).display_width());
                let body = match theme.color {
                    true => format!(
                        "{bg}{}{}\x1b[0m",
                        trimmed.replace("\x1b[0m", &reset_bg),
                        " ".repeat(pad)
                    ),
                    false => format!("{trimmed}{}", " ".repeat(pad)),
                };
                rows.push(body);
            } else {
                rows.push(line);
            }
        }
        Self::from(ThemePaneBox {
            theme,
            title: "Appearance",
            badge: "3",
            focused,
            width: pane.width,
            height: pane.height,
            rows: &rows,
        })
    }
}

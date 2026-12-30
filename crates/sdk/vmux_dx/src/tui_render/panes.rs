use super::{
    CockpitAction, CockpitPanel, CockpitProfile, CockpitSelection, CockpitWorktree, Mascot,
    TerminalMode, WorktreeFolder,
};
use crate::tui_theme::{TextMeasure, Theme, ThemeFrame, ThemePaneBox, ThemePreset, ThemeSurface};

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
        let theme = Theme::from(pane.mode);
        let p = theme.palette;
        let focused = pane.panel == CockpitPanel::Spaces;
        let inner = pane.width.saturating_sub(1);
        let surface_row = |text: &str| {
            let trimmed = format!("{:.inner$}", TextMeasure(text));
            let pad = inner.saturating_sub(usize::from(TextMeasure(&trimmed)));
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
        let header = format!(
            " {} {}",
            ThemeSurface::Primary(theme, "●"),
            ThemeSurface::Bold(theme, space_name)
        );
        rows.push(surface_row(&header));
        rows.push(format!("   {}", ThemeSurface::Muted(theme, &space_meta)));
        rows.push(String::new());
        let spaces_head = if focused {
            ThemeSurface::Primary(theme, "SPACES")
        } else {
            ThemeSurface::Muted(theme, "SPACES")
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
                ThemeSurface::Primary(theme, "●").to_string()
            } else {
                ThemeSurface::Muted(theme, "○").to_string()
            };
            let suffix = if wt.current {
                format!(" {}", ThemeSurface::Muted(theme, "·"))
            } else {
                String::new()
            };
            let name = if selected {
                ThemeSurface::Bold(theme, display).to_string()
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
        let head = format!(" {}", ThemeSurface::Muted(theme, section.heading));
        let line = format!(
            " {} {}",
            if section.active {
                ThemeSurface::Primary(theme, section.glyph).to_string()
            } else {
                ThemeSurface::Muted(theme, section.glyph).to_string()
            },
            if section.active {
                ThemeSurface::Bold(theme, section.title).to_string()
            } else {
                ThemeSurface::Muted(theme, section.title).to_string()
            }
        );
        let row = if section.active {
            let trimmed = format!("{:.*}", section.inner, TextMeasure(&line));
            let pad = section
                .inner
                .saturating_sub(usize::from(TextMeasure(&trimmed)));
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
        let theme = Theme::from(pane.mode);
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
                ThemeSurface::Primary(theme, "›").to_string()
            } else {
                " ".into()
            };
            let dot = if wt.dirty && theme.color {
                format!("{}●\x1b[0m", p.gold)
            } else if wt.dirty {
                "●".to_owned()
            } else if selected {
                ThemeSurface::Primary(theme, "●").to_string()
            } else {
                ThemeSurface::Muted(theme, "○").to_string()
            };
            let suffix = if wt.current {
                format!(" {}", ThemeSurface::Muted(theme, "· current"))
            } else {
                format!(
                    " {}",
                    ThemeSurface::Muted(theme, WorktreeFolder::from(*wt).0)
                )
            };
            let name = if selected {
                ThemeSurface::Bold(theme, display).to_string()
            } else if theme.color {
                format!("{}{display}\x1b[0m", p.fg)
            } else {
                (*display).to_owned()
            };
            let line = format!(" {cursor} {dot} {name}{suffix}");
            if selected {
                let trimmed = format!("{:.inner$}", TextMeasure(&line));
                let pad = inner.saturating_sub(usize::from(TextMeasure(&trimmed)));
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
        let theme = Theme::from(pane.mode);
        let p = theme.palette;
        let focused = pane.panel == CockpitPanel::Actions;
        let inner = pane.width.saturating_sub(2);
        let mut rows = vec![String::new()];
        for (index, item) in CockpitAction::ALL.iter().enumerate() {
            let selected = index == pane.selection.action_index;
            let cursor = if selected && focused {
                ThemeSurface::Primary(theme, "›").to_string()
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
                ThemeSurface::Accent(theme, raw_glyph).to_string()
            } else {
                ThemeSurface::Muted(theme, raw_glyph).to_string()
            };
            let raw_label = item.as_ref();
            let label = if selected {
                ThemeSurface::Bold(theme, raw_label).to_string()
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
                let pad = inner.saturating_sub(usize::from(TextMeasure(&trimmed)));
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
        rows.push(format!("   {}", ThemeSurface::Muted(theme, subtitle)));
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
        let theme = Theme::from(pane.mode);
        let (p, focused, inner) = (
            theme.palette,
            pane.panel == CockpitPanel::Themes,
            pane.width.saturating_sub(2),
        );
        let muted = |s: &str| ThemeSurface::Muted(theme, s).to_string();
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
            if bool::from(action) && pane.profile != CockpitProfile::Dev {
                cmd.push_str(&format!(" -p {}", pane.profile.as_ref()));
            }
        }
        let frames: &[&str] = Mascot::from(action).into();
        let face = ThemeSurface::Accent(theme, frames[(pane.frame / 4) % frames.len()]);
        let mut rows = vec![
            String::new(),
            format!("  {face}  {}", text(action.as_ref())),
            String::new(),
            format!("  {}  {}", muted("$"), ThemeSurface::Primary(theme, &cmd)),
        ];
        if let Some((display, wt)) = selected_wt {
            let (col, lbl) = if wt.dirty {
                (p.gold, "modified")
            } else {
                (p.green, "clean")
            };
            let st = if theme.color {
                format!("{col}{lbl}\x1b[0m")
            } else {
                lbl.to_owned()
            };
            rows.push(format!("  {}  {}  {st}", muted("space"), text(display)));
            rows.push(format!(
                "  {}  {}",
                muted("dir  "),
                muted(WorktreeFolder::from(*wt).0)
            ));
        }
        rows.extend([String::new(), format!("  {}", muted("Themes"))]);
        let avail = pane.height.saturating_sub(rows.len() + 3).clamp(4, 15);
        let start = usize::from(pane.mode.theme).saturating_sub(avail / 2);
        let bg = format!("\x1b[48;2;{};{};{}m", p.surface.0, p.surface.1, p.surface.2);
        let reset_bg = format!("\x1b[0m{bg}");
        for preset in ThemePreset::ALL.iter().skip(start).take(avail).copied() {
            let selected = preset == pane.mode.theme;
            let cursor = match (selected, focused) {
                (true, true) => ThemeSurface::Primary(theme, "›").to_string(),
                (true, false) => ThemeSurface::Accent(theme, "·").to_string(),
                (false, _) => muted(" "),
            };
            let name = match selected {
                true => ThemeSurface::Bold(theme, preset.as_ref()).to_string(),
                false => muted(preset.as_ref()),
            };
            let line = format!(" {cursor} {}  {name}", Theme::from((preset, theme.color)));
            if !selected {
                rows.push(line);
                continue;
            }
            let trimmed = format!("{:.inner$}", TextMeasure(&line));
            let pad = " ".repeat(inner.saturating_sub(usize::from(TextMeasure(&trimmed))));
            let styled = trimmed.replace("\x1b[0m", &reset_bg);
            rows.push(if theme.color {
                format!("{bg}{styled}{pad}\x1b[0m")
            } else {
                format!("{trimmed}{pad}")
            });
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

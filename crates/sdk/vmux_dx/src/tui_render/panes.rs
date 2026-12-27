use super::{
    CockpitAction, CockpitPanel, CockpitProfile, CockpitSelection, CockpitWorktree, TerminalMode,
};
use crate::tui_theme::{TextMeasure, Theme, ThemeFrame, ThemePreset, ThemeSurface};

pub(super) struct SideSheetPane<'a> {
    pub(super) mode: TerminalMode,
    pub(super) worktrees: &'a [(&'a str, &'a CockpitWorktree)],
}

impl SideSheetPane<'_> {
    pub(super) fn build(
        &self,
        width: usize,
        height: usize,
        panel: CockpitPanel,
        worktree_index: usize,
    ) -> Vec<String> {
        let theme = super::TerminalModeOps(self.mode).theme();
        let focused = panel == CockpitPanel::Spaces;
        let inner = width.saturating_sub(1);
        let mut rows = Vec::new();
        let (space_name, space_meta) = self
            .worktrees
            .get(worktree_index)
            .map(|(display, wt)| {
                let state = if wt.dirty { "modified" } else { "clean" };
                (
                    *display,
                    format!("{state} · {}", super::WorktreeFolder::from(*wt).0),
                )
            })
            .unwrap_or(("workspace", "current checkout".into()));
        rows.push(ThemeFrame(theme).space_header_row(space_name, false, inner));
        rows.push(format!("   {}", theme.muted(&space_meta)));
        rows.push(String::new());
        let spaces_head = if focused {
            theme.primary("SPACES")
        } else {
            theme.muted("SPACES")
        };
        rows.push(format!(" {spaces_head}"));
        let max_wt = height.saturating_sub(14).clamp(3, 12);
        let start = worktree_index.saturating_sub(max_wt / 2);
        let end = (start + max_wt).min(self.worktrees.len());
        for (index, (display, wt)) in self.worktrees.iter().enumerate().take(end).skip(start) {
            let selected = index == worktree_index;
            let dot = if wt.dirty {
                theme.gold("●")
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
            } else {
                theme.text(display)
            };
            let line = format!(" {dot} {name}{suffix}");
            if selected && focused {
                rows.push(ThemeSurface(theme).surface_row(&line, inner));
            } else {
                rows.push(line);
            }
        }
        rows.push(String::new());
        let section = SideSheetSection { theme, inner };
        section.push(
            &mut rows,
            "PANE 1",
            "▸",
            "Commands",
            panel == CockpitPanel::Actions,
        );
        rows.push(String::new());
        section.push(
            &mut rows,
            "PANE 2",
            "✦",
            "Appearance",
            panel == CockpitPanel::Themes,
        );
        ThemeFrame(theme).sidebar_column(&rows, width, height, focused)
    }
}

struct SideSheetSection {
    theme: Theme,
    inner: usize,
}

impl SideSheetSection {
    fn push(&self, rows: &mut Vec<String>, heading: &str, glyph: &str, title: &str, active: bool) {
        let theme = self.theme;
        rows.push(format!(" {}", theme.muted(heading)));
        let line = format!(
            " {} {}",
            if active {
                theme.primary(glyph)
            } else {
                theme.muted(glyph)
            },
            if active {
                theme.bold(title)
            } else {
                theme.muted(title)
            }
        );
        if active {
            rows.push(ThemeSurface(theme).surface_row(&line, self.inner));
        } else {
            rows.push(line);
        }
    }
}

pub(super) struct SpacesPane<'a> {
    pub(super) mode: TerminalMode,
    pub(super) worktrees: &'a [(&'a str, &'a CockpitWorktree)],
}

impl SpacesPane<'_> {
    pub(super) fn build(
        &self,
        width: usize,
        height: usize,
        panel: CockpitPanel,
        worktree_index: usize,
    ) -> Vec<String> {
        let theme = super::TerminalModeOps(self.mode).theme();
        let focused = panel == CockpitPanel::Spaces;
        let inner = width.saturating_sub(2);
        let mut rows = vec![String::new()];
        let max_wt = height.saturating_sub(4).clamp(3, 16);
        let start = worktree_index.saturating_sub(max_wt / 2);
        let end = (start + max_wt).min(self.worktrees.len());
        for (index, (display, wt)) in self.worktrees.iter().enumerate().take(end).skip(start) {
            let selected = index == worktree_index;
            let cursor = if selected && focused {
                theme.primary("›")
            } else {
                " ".into()
            };
            let dot = if wt.dirty {
                theme.gold("●")
            } else if selected {
                theme.primary("●")
            } else {
                theme.muted("○")
            };
            let suffix = if wt.current {
                format!(" {}", theme.muted("· current"))
            } else {
                format!(" {}", theme.muted(super::WorktreeFolder::from(*wt).0))
            };
            let name = if selected {
                theme.bold(display)
            } else {
                theme.text(display)
            };
            let line = format!(" {cursor} {dot} {name}{suffix}");
            if selected {
                rows.push(ThemeSurface(theme).surface_row(&line, inner));
            } else {
                rows.push(line);
            }
        }
        super::CardRenderer(self.mode).pane_box("Spaces", "1", focused, width, height, &rows)
    }
}

pub(super) struct ActionsPane {
    pub(super) mode: TerminalMode,
}

impl ActionsPane {
    pub(super) fn build(
        &self,
        width: usize,
        height: usize,
        panel: CockpitPanel,
        selection: CockpitSelection,
    ) -> Vec<String> {
        let theme = super::TerminalModeOps(self.mode).theme();
        let focused = panel == CockpitPanel::Actions;
        let inner = width.saturating_sub(2);
        let mut rows = vec![String::new()];
        for (index, item) in CockpitAction::ALL.iter().enumerate() {
            let selected = index == selection.action_index;
            let cursor = if selected && focused {
                theme.primary("›")
            } else {
                " ".into()
            };
            let glyph = if selected {
                theme.accent(item.glyph())
            } else {
                theme.muted(item.glyph())
            };
            let label = if selected {
                theme.bold(item.label())
            } else {
                theme.text(item.label())
            };
            let line = format!(" {cursor} {glyph} {label}");
            if selected {
                rows.push(ThemeSurface(theme).surface_row(&line, inner));
            } else {
                rows.push(line);
            }
        }
        rows.push(String::new());
        rows.push(format!(
            "   {}",
            theme.muted(super::CockpitSelectionOps(selection).action().subtitle())
        ));
        super::CardRenderer(self.mode).pane_box("Commands", "2", focused, width, height, &rows)
    }

    pub(super) fn footer_bar(
        &self,
        width: usize,
        leader_active: bool,
        status_notice: Option<&str>,
    ) -> String {
        let theme = super::TerminalModeOps(self.mode).theme();
        let text = if leader_active {
            format!(
                "{}  {}",
                theme.fg_bold(theme.palette().gold, "Ctrl+b"),
                theme.text(
                    "h/l pane · o next · z zoom · s sidebar · n/p tab · 1-3 jump · esc cancel"
                )
            )
        } else if let Some(notice) = status_notice {
            format!("{} {}", theme.gold("!"), theme.gold(notice))
        } else {
            format!(
                "{} {}  {} {}  {} {}  {} {}  {} {}  {} {}",
                theme.text("Ctrl+b"),
                theme.muted("h/l/o/z/s"),
                theme.text("Tab/1-3"),
                theme.muted("pane"),
                theme.text("↑↓"),
                theme.muted("move"),
                theme.text("←→"),
                theme.muted("tab"),
                theme.text("t"),
                theme.muted("theme"),
                theme.text("↵/q"),
                theme.muted("run/quit")
            )
        };
        TextMeasure(&text).truncate_ellipsis(width)
    }
}

pub(super) struct InspectorPane<'a> {
    pub(super) mode: TerminalMode,
    pub(super) worktrees: &'a [(&'a str, &'a CockpitWorktree)],
}

impl InspectorPane<'_> {
    pub(super) fn build(
        &self,
        width: usize,
        height: usize,
        panel: CockpitPanel,
        selection: CockpitSelection,
        profile: CockpitProfile,
        frame: usize,
    ) -> Vec<String> {
        let theme = super::TerminalModeOps(self.mode).theme();
        let focused = panel == CockpitPanel::Themes;
        let inner = width.saturating_sub(2);
        let action = super::CockpitSelectionOps(selection).action();
        let branch = self
            .worktrees
            .get(selection.worktree_index)
            .and_then(|(_, wt)| wt.branch.as_deref());
        let cmd = action.preview_command(branch, profile);
        let face = theme.accent(action.mascot().face(frame / 4));
        let mut rows = vec![
            String::new(),
            format!("  {face}  {}", theme.text(action.label())),
            String::new(),
            format!("  {}  {}", theme.muted("$"), theme.primary(&cmd)),
        ];
        if let Some((display, wt)) = self.worktrees.get(selection.worktree_index) {
            let status = if wt.dirty {
                theme.gold("modified")
            } else {
                theme.green("clean")
            };
            rows.push(format!(
                "  {}  {}  {}",
                theme.muted("space"),
                theme.text(display),
                status
            ));
            rows.push(format!(
                "  {}  {}",
                theme.muted("dir  "),
                theme.muted(super::WorktreeFolder::from(*wt).0)
            ));
        }
        rows.push(String::new());
        rows.push(format!("  {}", theme.muted("Themes")));
        let avail = height.saturating_sub(rows.len() + 3).clamp(4, 15);
        let active_idx = self.mode.theme.index();
        let start = active_idx.saturating_sub(avail / 2);
        let end = (start + avail).min(ThemePreset::ALL.len());
        for preset in ThemePreset::ALL.iter().take(end).skip(start).copied() {
            let selected = preset == self.mode.theme;
            let cursor = if selected && focused {
                theme.primary("›")
            } else if selected {
                theme.accent("·")
            } else {
                " ".into()
            };
            let name = if selected {
                theme.bold(preset.id())
            } else {
                theme.muted(preset.id())
            };
            let line = format!(" {cursor} {}  {name}", ThemeSurface(theme).swatches(preset));
            if selected {
                rows.push(ThemeSurface(theme).surface_row(&line, inner));
            } else {
                rows.push(line);
            }
        }
        super::CardRenderer(self.mode).pane_box("Appearance", "3", focused, width, height, &rows)
    }
}

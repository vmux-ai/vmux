use vmux_tui::{Theme, ThemePreset};

use super::{
    CockpitAction, CockpitPanel, CockpitProfile, CockpitSelection, CockpitWorktree, TerminalMode,
};

pub(super) fn build_side_sheet(
    mode: TerminalMode,
    width: usize,
    height: usize,
    panel: CockpitPanel,
    worktree_index: usize,
    worktrees: &[(&str, &CockpitWorktree)],
) -> Vec<String> {
    let theme = mode.theme();
    let focused = panel == CockpitPanel::Spaces;
    let inner = width.saturating_sub(1);
    let sep = if focused {
        theme.primary("│")
    } else {
        theme.muted("│")
    };
    let mut rows = Vec::new();
    let (space_name, space_meta) = worktrees
        .get(worktree_index)
        .map(|(display, wt)| {
            let state = if wt.dirty { "modified" } else { "clean" };
            (*display, format!("{state} · {}", wt.folder()))
        })
        .unwrap_or(("workspace", "current checkout".into()));
    let dots = format!(
        "{} {} {}",
        theme.muted("●"),
        theme.muted("●"),
        theme.muted("●")
    );
    rows.push(format!("{dots}  {}", theme.muted("vmux")));
    rows.push(String::new());
    let card_top = format!(" {} {}", theme.primary("●"), theme.bold(space_name));
    rows.push(theme.surface_row(&card_top, inner));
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
    let end = (start + max_wt).min(worktrees.len());
    for (index, (display, wt)) in worktrees.iter().enumerate().take(end).skip(start) {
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
            rows.push(theme.surface_row(&line, inner));
        } else {
            rows.push(line);
        }
    }
    rows.push(String::new());
    push_side_pane(
        &mut rows,
        theme,
        inner,
        "PANE 1",
        "▸",
        "Commands",
        panel == CockpitPanel::Actions,
    );
    rows.push(String::new());
    push_side_pane(
        &mut rows,
        theme,
        inner,
        "PANE 2",
        "✦",
        "Appearance",
        panel == CockpitPanel::Themes,
    );
    let mut out = Vec::with_capacity(height);
    for index in 0..height {
        let raw = rows.get(index).map(String::as_str).unwrap_or("");
        let fitted = Theme::truncate_ellipsis(raw, inner);
        let pad = inner.saturating_sub(Theme::display_width(&fitted));
        out.push(format!("{fitted}{}{sep}", " ".repeat(pad)));
    }
    out
}

fn push_side_pane(
    rows: &mut Vec<String>,
    theme: Theme,
    inner: usize,
    heading: &str,
    glyph: &str,
    title: &str,
    active: bool,
) {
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
        rows.push(theme.surface_row(&line, inner));
    } else {
        rows.push(line);
    }
}

pub(super) fn build_spaces_pane(
    mode: TerminalMode,
    width: usize,
    height: usize,
    panel: CockpitPanel,
    worktree_index: usize,
    worktrees: &[(&str, &CockpitWorktree)],
) -> Vec<String> {
    let theme = mode.theme();
    let focused = panel == CockpitPanel::Spaces;
    let inner = width.saturating_sub(2);
    let mut rows = vec![String::new()];
    let max_wt = height.saturating_sub(4).clamp(3, 16);
    let start = worktree_index.saturating_sub(max_wt / 2);
    let end = (start + max_wt).min(worktrees.len());
    for (index, (display, wt)) in worktrees.iter().enumerate().take(end).skip(start) {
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
            format!(" {}", theme.muted(wt.folder()))
        };
        let name = if selected {
            theme.bold(display)
        } else {
            theme.text(display)
        };
        let line = format!(" {cursor} {dot} {name}{suffix}");
        if selected {
            rows.push(theme.surface_row(&line, inner));
        } else {
            rows.push(line);
        }
    }
    mode.pane_box("Spaces", "1", focused, width, height, &rows)
}

pub(super) fn build_actions_pane(
    mode: TerminalMode,
    width: usize,
    height: usize,
    panel: CockpitPanel,
    selection: CockpitSelection,
) -> Vec<String> {
    let theme = mode.theme();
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
            rows.push(theme.surface_row(&line, inner));
        } else {
            rows.push(line);
        }
    }
    rows.push(String::new());
    rows.push(format!("   {}", theme.muted(selection.action().subtitle())));
    mode.pane_box("Commands", "2", focused, width, height, &rows)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_inspector_pane(
    mode: TerminalMode,
    width: usize,
    height: usize,
    panel: CockpitPanel,
    selection: CockpitSelection,
    profile: CockpitProfile,
    frame: usize,
    worktrees: &[(&str, &CockpitWorktree)],
) -> Vec<String> {
    let theme = mode.theme();
    let focused = panel == CockpitPanel::Themes;
    let inner = width.saturating_sub(2);
    let action = selection.action();
    let branch = worktrees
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
    if let Some((display, wt)) = worktrees.get(selection.worktree_index) {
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
            theme.muted(wt.folder())
        ));
    }
    rows.push(String::new());
    rows.push(format!("  {}", theme.muted("Themes")));
    let avail = height.saturating_sub(rows.len() + 3).clamp(4, 15);
    let active_idx = mode.theme.index();
    let start = active_idx.saturating_sub(avail / 2);
    let end = (start + avail).min(ThemePreset::ALL.len());
    for preset in ThemePreset::ALL.iter().take(end).skip(start).copied() {
        let selected = preset == mode.theme;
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
        let line = format!(" {cursor} {}  {name}", theme.swatches(preset));
        if selected {
            rows.push(theme.surface_row(&line, inner));
        } else {
            rows.push(line);
        }
    }
    mode.pane_box("Appearance", "3", focused, width, height, &rows)
}

pub(super) fn footer_bar(
    mode: TerminalMode,
    width: usize,
    leader_active: bool,
    status_notice: Option<&str>,
) -> String {
    let theme = mode.theme();
    let text = if leader_active {
        format!(
            "{}  {}",
            theme.fg_bold(theme.palette().gold, "Ctrl+b"),
            theme.text("h/l pane · o next · z zoom · s sidebar · n/p tab · 1-3 jump · esc cancel")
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
    Theme::truncate_ellipsis(&text, width)
}

pub(super) fn join_columns(columns: &[Vec<String>]) -> Vec<String> {
    let rows = columns.iter().map(Vec::len).max().unwrap_or(0);
    let mut out = Vec::with_capacity(rows);
    for row in 0..rows {
        let line = columns
            .iter()
            .map(|col| col.get(row).map(String::as_str).unwrap_or(""))
            .collect::<Vec<_>>()
            .join(" ");
        out.push(line);
    }
    out
}

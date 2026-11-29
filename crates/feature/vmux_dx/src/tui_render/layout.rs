use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_tui::Theme;

use super::input::{CockpitWorktrees, RenderableCockpits};
use super::panes::{
    build_actions_pane, build_inspector_pane, build_side_sheet, build_spaces_pane, footer_bar,
    join_columns,
};
use super::{
    CleanPrompt, CockpitLayout, CockpitPanel, CockpitProfile, CockpitSelection, CockpitSet,
    CockpitWorktree, PromptFrame, PromptSelection, RenderedFrame, TerminalMode,
};

pub(super) struct CockpitLayoutPlugin;

impl Plugin for CockpitLayoutPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (render_cockpit, render_prompt).in_set(CockpitSet::Render),
        );
    }
}

fn render_cockpit(
    mut cockpits: RenderableCockpits,
    worktrees: CockpitWorktrees,
    mode: Res<TerminalMode>,
) {
    for (
        entity,
        focus,
        selection,
        profile,
        layout,
        frame,
        status,
        storage,
        viewport,
        mut rendered,
    ) in &mut cockpits
    {
        let items = worktrees.ordered(entity);
        let render_mode = TerminalMode {
            width: viewport.cols,
            ..*mode
        };
        let width = usize::from(viewport.cols).max(56);
        let height = usize::from(viewport.rows).max(16);
        let body_h = height.saturating_sub(1);
        let usable = width.saturating_sub(2);
        let show_sidebar = layout.sidebar_open && usable >= 78;
        let (side_w, main_w) = if show_sidebar {
            let sw = ((usable * 22) / 100).clamp(24, 34);
            (sw, usable.saturating_sub(sw + 1))
        } else {
            (0, usable)
        };
        let main_lines = build_main_area(
            render_mode,
            main_w,
            body_h,
            show_sidebar,
            focus.0,
            *selection,
            *profile,
            *layout,
            frame.0,
            storage.0,
            &items,
        );
        let composed = if show_sidebar {
            let side_lines = build_side_sheet(
                render_mode,
                side_w,
                body_h,
                focus.0,
                selection.worktree_index,
                &items,
            );
            join_columns(&[side_lines, main_lines])
        } else {
            main_lines
        };
        let mut out = String::new();
        for line in composed {
            out.push(' ');
            out.push_str(&line);
            out.push('\n');
        }
        out.push(' ');
        out.push_str(&footer_bar(
            render_mode,
            usable,
            layout.leader_active,
            status.0.as_deref(),
        ));
        rendered.0 = out;
    }
}

fn render_prompt(
    mut prompts: Query<(
        &CleanPrompt,
        &PromptSelection,
        &PromptFrame,
        &mut RenderedFrame,
    )>,
    mode: Res<TerminalMode>,
) {
    for (prompt, selection, frame, mut rendered) in &mut prompts {
        rendered.0 = mode.clean_prompt(
            frame.0,
            selection.0,
            prompt.reclaimable_count,
            prompt.free_bytes,
            prompt.cache_bytes,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn build_main_area(
    mode: TerminalMode,
    width: usize,
    height: usize,
    sidebar_visible: bool,
    panel: CockpitPanel,
    selection: CockpitSelection,
    profile: CockpitProfile,
    layout: CockpitLayout,
    frame: usize,
    free_bytes: Option<u64>,
    worktrees: &[(&str, &CockpitWorktree)],
) -> Vec<String> {
    let pane_h = height.saturating_sub(3).max(8);
    let mut out = vec![
        tab_strip(mode, width, profile, layout.zoomed, free_bytes),
        url_bar(mode, width, panel, selection, worktrees),
        String::new(),
    ];
    let panes = if layout.zoomed || width < 66 {
        match panel {
            CockpitPanel::Themes => build_inspector_pane(
                mode, width, pane_h, panel, selection, profile, frame, worktrees,
            ),
            CockpitPanel::Spaces if !sidebar_visible && !worktrees.is_empty() => build_spaces_pane(
                mode,
                width,
                pane_h,
                panel,
                selection.worktree_index,
                worktrees,
            ),
            _ => build_actions_pane(mode, width, pane_h, panel, selection),
        }
    } else if !sidebar_visible && panel == CockpitPanel::Spaces && !worktrees.is_empty() {
        let w1 = (width.saturating_sub(1) * 48) / 100;
        let w2 = width.saturating_sub(w1 + 1);
        let p1 = build_spaces_pane(mode, w1, pane_h, panel, selection.worktree_index, worktrees);
        let p2 = build_actions_pane(mode, w2, pane_h, panel, selection);
        join_columns(&[p1, p2])
    } else {
        let w1 = (width.saturating_sub(1) * 48) / 100;
        let w2 = width.saturating_sub(w1 + 1);
        let p1 = build_actions_pane(mode, w1, pane_h, panel, selection);
        let p2 = build_inspector_pane(
            mode, w2, pane_h, panel, selection, profile, frame, worktrees,
        );
        join_columns(&[p1, p2])
    };
    out.extend(panes);
    out
}

fn tab_strip(
    mode: TerminalMode,
    width: usize,
    profile: CockpitProfile,
    zoomed: bool,
    free_bytes: Option<u64>,
) -> String {
    let theme = mode.theme();
    let mut tabs = Vec::new();
    for candidate in [
        CockpitProfile::Dev,
        CockpitProfile::Local,
        CockpitProfile::Release,
    ] {
        let label = format!("  {}  ", candidate.as_str());
        if candidate == profile {
            tabs.push(theme.surface_row(&theme.bold(&label), label.len()));
        } else {
            tabs.push(theme.muted(&label));
        }
    }
    let zoom = if zoomed {
        format!("  {}", theme.gold("zoom"))
    } else {
        String::new()
    };
    let left = format!("{} {}{zoom}", tabs.join(" "), theme.muted("+"));
    let right = match free_bytes {
        Some(bytes) => theme.muted(&format!("{:.1} GiB free", TerminalMode::gib(bytes))),
        None => String::new(),
    };
    let used = Theme::display_width(&left) + Theme::display_width(&right);
    let gap = width.saturating_sub(used).max(2);
    Theme::truncate_ellipsis(&format!("{left}{}{right}", " ".repeat(gap)), width)
}

fn url_bar(
    mode: TerminalMode,
    width: usize,
    panel: CockpitPanel,
    selection: CockpitSelection,
    worktrees: &[(&str, &CockpitWorktree)],
) -> String {
    let theme = mode.theme();
    let nav = theme.muted("←  →  ↻");
    let url = match panel {
        CockpitPanel::Spaces => {
            let branch = worktrees
                .get(selection.worktree_index)
                .and_then(|(_, wt)| wt.branch.as_deref())
                .unwrap_or("current");
            format!("vmux://spaces/{branch}")
        }
        CockpitPanel::Actions => {
            let slug = selection
                .action()
                .label()
                .to_ascii_lowercase()
                .replace(' ', "-");
            format!("vmux://commands/{slug}")
        }
        CockpitPanel::Themes => format!("vmux://settings/appearance?theme={}", mode.theme.id()),
    };
    let right = format!(
        "{} {}",
        theme.swatches(mode.theme),
        theme.muted(mode.theme.id())
    );
    let nav_w = Theme::display_width(&nav);
    let right_w = Theme::display_width(&right);
    let addr_w = width.saturating_sub(nav_w + right_w + 6).max(16);
    let addr = theme.surface_row(&theme.text(&format!("  {url}")), addr_w);
    format!("{nav}   {addr}   {right}")
}

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::Order;

use super::panes::{ActionsPane, InspectorPane, SideSheetPane, SpacesPane};
use super::{
    CleanPrompt, Cockpit, CockpitFocus, CockpitFrame, CockpitLayout, CockpitPanel, CockpitProfile,
    CockpitSelection, CockpitSet, CockpitStatus, CockpitStorage, CockpitViewport, CockpitWorktree,
    PromptFrame, PromptSelection, RenderedFrame, TerminalMode,
};
use crate::tui_theme::{SplitLayout, TextMeasure, ThemePaneBox, ThemeSurface};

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
    mut cockpits: Query<
        (
            Entity,
            &CockpitFocus,
            &CockpitSelection,
            &CockpitProfile,
            &CockpitLayout,
            &CockpitFrame,
            &CockpitStatus,
            &CockpitStorage,
            &CockpitViewport,
            &mut RenderedFrame,
        ),
        With<Cockpit>,
    >,
    worktrees: Query<(&ChildOf, &Order, &Name, &CockpitWorktree)>,
    mode: Single<&TerminalMode>,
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
        let mut rows: Vec<(u32, &str, &CockpitWorktree)> = worktrees
            .iter()
            .filter(|(parent, _, _, _)| parent.parent() == entity)
            .map(|(_, order, name, wt)| (order.0, name.as_str(), wt))
            .collect();
        rows.sort_by_key(|(order, _, _)| *order);
        let items: Vec<(&str, &CockpitWorktree)> =
            rows.into_iter().map(|(_, name, wt)| (name, wt)).collect();
        let render_mode = TerminalMode {
            width: viewport.cols,
            ..**mode
        };
        let width = usize::from(viewport.cols).max(56);
        let height = usize::from(viewport.rows).max(16);
        let body_h = height.saturating_sub(1);
        let usable = width.saturating_sub(2);
        let (side_w, main_w) = SplitLayout {
            total_width: usable,
            sidebar_open: layout.sidebar_open,
            ratio_pct: 22,
            min_side: 24,
            max_side: 34,
        }
        .widths();
        let show_sidebar = side_w > 0;
        let main_lines = CockpitMainArea {
            mode: render_mode,
            width: main_w,
            height: body_h,
            worktrees: &items,
        }
        .build(
            show_sidebar,
            focus.0,
            *selection,
            *profile,
            *layout,
            frame.0,
            storage.0,
        );
        let composed = if show_sidebar {
            let side_lines = SideSheetPane {
                mode: render_mode,
                worktrees: &items,
            }
            .build(side_w, body_h, focus.0, selection.worktree_index);
            ThemePaneBox::join_columns(&[side_lines, main_lines], " ")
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
        out.push_str(&ActionsPane { mode: render_mode }.footer_bar(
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
    mode: Single<&TerminalMode>,
) {
    for (prompt, selection, frame, mut rendered) in &mut prompts {
        rendered.0 = super::PromptRenderer(**mode).clean_prompt(
            frame.0,
            selection.0,
            prompt.reclaimable_count,
            prompt.free_bytes,
            prompt.cache_bytes,
        );
    }
}

struct CockpitMainArea<'a> {
    mode: TerminalMode,
    width: usize,
    height: usize,
    worktrees: &'a [(&'a str, &'a CockpitWorktree)],
}

impl CockpitMainArea<'_> {
    fn build(
        &self,
        sidebar_visible: bool,
        panel: CockpitPanel,
        selection: CockpitSelection,
        profile: CockpitProfile,
        layout: CockpitLayout,
        frame: usize,
        free_bytes: Option<u64>,
    ) -> Vec<String> {
        let pane_h = self.height.saturating_sub(3).max(8);
        let bars = CockpitBars {
            mode: self.mode,
            width: self.width,
        };
        let mut out = vec![
            bars.tab_strip(profile, layout.zoomed, free_bytes),
            bars.url_bar(panel, selection, self.worktrees),
            String::new(),
        ];
        let actions = ActionsPane { mode: self.mode };
        let spaces = SpacesPane {
            mode: self.mode,
            worktrees: self.worktrees,
        };
        let inspector = InspectorPane {
            mode: self.mode,
            worktrees: self.worktrees,
        };
        let panes = if layout.zoomed || self.width < 66 {
            match panel {
                CockpitPanel::Themes => {
                    inspector.build(self.width, pane_h, panel, selection, profile, frame)
                }
                CockpitPanel::Spaces if !sidebar_visible && !self.worktrees.is_empty() => {
                    spaces.build(self.width, pane_h, panel, selection.worktree_index)
                }
                _ => actions.build(self.width, pane_h, panel, selection),
            }
        } else if !sidebar_visible && panel == CockpitPanel::Spaces && !self.worktrees.is_empty() {
            let w1 = (self.width.saturating_sub(1) * 48) / 100;
            let w2 = self.width.saturating_sub(w1 + 1);
            let p1 = spaces.build(w1, pane_h, panel, selection.worktree_index);
            let p2 = actions.build(w2, pane_h, panel, selection);
            ThemePaneBox::join_columns(&[p1, p2], " ")
        } else {
            let w1 = (self.width.saturating_sub(1) * 48) / 100;
            let w2 = self.width.saturating_sub(w1 + 1);
            let p1 = actions.build(w1, pane_h, panel, selection);
            let p2 = inspector.build(w2, pane_h, panel, selection, profile, frame);
            ThemePaneBox::join_columns(&[p1, p2], " ")
        };
        out.extend(panes);
        out
    }
}

struct CockpitBars {
    mode: TerminalMode,
    width: usize,
}

impl CockpitBars {
    fn tab_strip(&self, profile: CockpitProfile, zoomed: bool, free_bytes: Option<u64>) -> String {
        let theme = super::TerminalModeOps(self.mode).theme();
        let mut tabs = Vec::new();
        for candidate in [
            CockpitProfile::Dev,
            CockpitProfile::Local,
            CockpitProfile::Release,
        ] {
            let label = format!("  {}  ", super::CockpitProfileOps(candidate).as_str());
            if candidate == profile {
                tabs.push(ThemeSurface(theme).surface_row(&theme.bold(&label), label.len()));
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
            Some(bytes) => theme.muted(&format!("{:.1} GiB free", super::ByteSize(bytes).gib())),
            None => String::new(),
        };
        let used = TextMeasure(&left).display_width() + TextMeasure(&right).display_width();
        let gap = self.width.saturating_sub(used).max(2);
        TextMeasure(&format!("{left}{}{right}", " ".repeat(gap))).truncate_ellipsis(self.width)
    }

    fn url_bar(
        &self,
        panel: CockpitPanel,
        selection: CockpitSelection,
        worktrees: &[(&str, &CockpitWorktree)],
    ) -> String {
        let theme = super::TerminalModeOps(self.mode).theme();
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
                let slug = super::CockpitSelectionOps(selection)
                    .action()
                    .label()
                    .to_ascii_lowercase()
                    .replace(' ', "-");
                format!("vmux://commands/{slug}")
            }
            CockpitPanel::Themes => {
                format!("vmux://settings/appearance?theme={}", self.mode.theme.id())
            }
        };
        let right = format!(
            "{} {}",
            ThemeSurface(theme).swatches(self.mode.theme),
            theme.muted(self.mode.theme.id())
        );
        let nav_w = TextMeasure(&nav).display_width();
        let right_w = TextMeasure(&right).display_width();
        let addr_w = self.width.saturating_sub(nav_w + right_w + 6).max(16);
        let addr = ThemeSurface(theme).surface_row(&theme.text(&format!("  {url}")), addr_w);
        format!("{nav}   {addr}   {right}")
    }
}

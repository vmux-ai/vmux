use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_api::VmuxRoute;
use vmux_ecs::Order;

use super::bars::{BarRenderer, ByteSize};
use super::cards::CardRenderer;
use super::panes::{ActionsPane, InspectorPane, SideSheetPane, SpacesPane};
use super::{
    CleanPrompt, Cockpit, CockpitAction, CockpitFocus, CockpitFrame, CockpitLayout, CockpitPanel,
    CockpitProfile, CockpitSelection, CockpitSet, CockpitStatus, CockpitStorage, CockpitViewport,
    CockpitWorktree, PromptFrame, PromptSelection, RenderedFrame, TerminalMode,
};
use crate::tui_theme::{SplitLayout, TextMeasure, Theme, ThemeSurface};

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
        let body_h = usize::from(viewport.rows).max(16).saturating_sub(1);
        let usable = width.saturating_sub(2);
        let (side_w, main_w) = <(usize, usize)>::from(SplitLayout {
            total_width: usable,
            sidebar_open: layout.sidebar_open,
            ratio_pct: 22,
            min_side: 24,
            max_side: 34,
        });
        let main_lines = Vec::<String>::from(CockpitMainArea {
            mode: render_mode,
            width: main_w,
            height: body_h,
            worktrees: &items,
            sidebar_visible: side_w > 0,
            panel: focus.0,
            selection: *selection,
            profile: *profile,
            layout: *layout,
            frame: frame.0,
            free_bytes: storage.0,
        });
        let mut out = String::new();
        if side_w > 0 {
            let side = Vec::<String>::from(SideSheetPane {
                mode: render_mode,
                worktrees: &items,
                width: side_w,
                height: body_h,
                panel: focus.0,
                worktree_index: selection.worktree_index,
            });
            for row in 0..side.len().max(main_lines.len()) {
                let left = side.get(row).map(String::as_str).unwrap_or("");
                let right = main_lines.get(row).map(String::as_str).unwrap_or("");
                out.push_str(&format!(" {left} {right}\n"));
            }
        } else {
            for line in main_lines {
                out.push_str(&format!(" {line}\n"));
            }
        }
        out.push(' ');
        out.push_str(&String::from(CockpitBars {
            mode: render_mode,
            width: usable,
            panel: focus.0,
            selection: *selection,
            profile: *profile,
            zoomed: layout.zoomed,
            free_bytes: storage.0,
            worktrees: &items,
            leader_active: layout.leader_active,
            status_notice: status.0.as_deref(),
        }));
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
        if mode.width < 56 {
            let choice = if selection.0 {
                "[Apply]/Keep"
            } else {
                "Apply/[Keep]"
            };
            let line = format!(
                "Clean {} caches ({:.1} GiB)? {choice}",
                prompt.reclaimable_count,
                f64::from(ByteSize(prompt.cache_bytes))
            );
            let max_w = usize::from(mode.width).max(1);
            rendered.0 = format!("{:.max_w$}\n", TextMeasure(&line));
            continue;
        }
        let theme = Theme::from(**mode);
        let p = theme.palette;
        let gauge = String::from(BarRenderer {
            mode: **mode,
            free_bytes: prompt.free_bytes,
            cache_bytes: prompt.cache_bytes,
            width: 16,
        });
        let apply_btn = if selection.0 {
            if theme.color {
                format!(
                    "\x1b[1;38;2;{};{};{}m› Apply cleanup\x1b[0m",
                    p.green.0, p.green.1, p.green.2
                )
            } else {
                "› Apply cleanup".to_owned()
            }
        } else {
            ThemeSurface::Muted(theme, "  Apply cleanup").to_string()
        };
        let keep_btn = if !selection.0 {
            if theme.color {
                format!(
                    "\x1b[1;38;2;{};{};{}m› Keep preview\x1b[0m",
                    p.primary.0, p.primary.1, p.primary.2
                )
            } else {
                "› Keep preview".to_owned()
            }
        } else {
            ThemeSurface::Muted(theme, "  Keep preview").to_string()
        };
        let plural = if prompt.reclaimable_count == 1 {
            "item"
        } else {
            "items"
        };
        const SPARKLES: [&str; 4] = ["✦", "✧", "·", "✧"];
        let sparkle =
            ThemeSurface::Accent(theme, SPARKLES[(frame.0 / 3) % SPARKLES.len()]).to_string();
        let lines = vec![
            format!(
                "{sparkle}  {} reclaimable cache {plural}",
                ThemeSurface::Bold(theme, &prompt.reclaimable_count.to_string()).to_string()
            ),
            format!(
                "   {gauge}  {} free · {} caches",
                if theme.color {
                    format!(
                        "{}{:.1} GiB\x1b[0m",
                        p.green,
                        f64::from(ByteSize(prompt.free_bytes))
                    )
                } else {
                    format!("{:.1} GiB", f64::from(ByteSize(prompt.free_bytes)))
                },
                ThemeSurface::Muted(
                    theme,
                    &format!("{:.1} GiB", f64::from(ByteSize(prompt.cache_bytes)))
                )
                .to_string()
            ),
            String::new(),
            format!("   {apply_btn}     {keep_btn}"),
            ThemeSurface::Muted(theme, "   ←/→ switch · y/n · ↵ confirm · esc cancel").to_string(),
        ];
        rendered.0 = String::from(CardRenderer {
            mode: **mode,
            prefix: "",
            title: "cache clean".to_owned(),
            title_rgb: p.gold,
            lines,
        });
    }
}

struct CockpitMainArea<'a> {
    mode: TerminalMode,
    width: usize,
    height: usize,
    worktrees: &'a [(&'a str, &'a CockpitWorktree)],
    sidebar_visible: bool,
    panel: CockpitPanel,
    selection: CockpitSelection,
    profile: CockpitProfile,
    layout: CockpitLayout,
    frame: usize,
    free_bytes: Option<u64>,
}

impl From<CockpitMainArea<'_>> for Vec<String> {
    fn from(area: CockpitMainArea<'_>) -> Self {
        let pane_h = area.height.saturating_sub(3).max(8);
        let [tabs, url] = <[String; 2]>::from(CockpitBars {
            mode: area.mode,
            width: area.width,
            panel: area.panel,
            selection: area.selection,
            profile: area.profile,
            zoomed: area.layout.zoomed,
            free_bytes: area.free_bytes,
            worktrees: area.worktrees,
            leader_active: false,
            status_notice: None,
        });
        let mut out = vec![tabs, url, String::new()];
        let mk_actions = |w| {
            Self::from(ActionsPane {
                mode: area.mode,
                width: w,
                height: pane_h,
                panel: area.panel,
                selection: area.selection,
            })
        };
        let mk_spaces = |w| {
            Self::from(SpacesPane {
                mode: area.mode,
                worktrees: area.worktrees,
                width: w,
                height: pane_h,
                panel: area.panel,
                worktree_index: area.selection.worktree_index,
            })
        };
        let mk_inspector = |w| {
            Self::from(InspectorPane {
                mode: area.mode,
                worktrees: area.worktrees,
                width: w,
                height: pane_h,
                panel: area.panel,
                selection: area.selection,
                profile: area.profile,
                frame: area.frame,
            })
        };
        if area.layout.zoomed || area.width < 66 {
            let panes = match area.panel {
                CockpitPanel::Themes => mk_inspector(area.width),
                CockpitPanel::Spaces if !area.sidebar_visible && !area.worktrees.is_empty() => {
                    mk_spaces(area.width)
                }
                _ => mk_actions(area.width),
            };
            out.extend(panes);
            return out;
        }
        let w1 = (area.width.saturating_sub(1) * 48) / 100;
        let w2 = area.width.saturating_sub(w1 + 1);
        let (p1, p2) = if !area.sidebar_visible
            && area.panel == CockpitPanel::Spaces
            && !area.worktrees.is_empty()
        {
            (mk_spaces(w1), mk_actions(w2))
        } else {
            (mk_actions(w1), mk_inspector(w2))
        };
        for row in 0..p1.len().max(p2.len()) {
            let left = p1.get(row).map(String::as_str).unwrap_or("");
            let right = p2.get(row).map(String::as_str).unwrap_or("");
            out.push(format!("{left} {right}"));
        }
        out
    }
}

struct CockpitBars<'a> {
    mode: TerminalMode,
    width: usize,
    panel: CockpitPanel,
    selection: CockpitSelection,
    profile: CockpitProfile,
    zoomed: bool,
    free_bytes: Option<u64>,
    worktrees: &'a [(&'a str, &'a CockpitWorktree)],
    leader_active: bool,
    status_notice: Option<&'a str>,
}

impl From<CockpitBars<'_>> for [String; 2] {
    fn from(bars: CockpitBars<'_>) -> Self {
        let theme = Theme::from(bars.mode);
        let p = theme.palette;
        let surface_row = |text: &str, width: usize| {
            let trimmed = format!("{:.width$}", TextMeasure(text));
            let pad = width.saturating_sub(usize::from(TextMeasure(&trimmed)));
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
        let mut tabs = Vec::new();
        for candidate in [
            CockpitProfile::Dev,
            CockpitProfile::Local,
            CockpitProfile::Release,
        ] {
            let label = format!("  {}  ", candidate.as_ref());
            if candidate == bars.profile {
                tabs.push(surface_row(
                    &ThemeSurface::Bold(theme, &label).to_string(),
                    label.len(),
                ));
            } else {
                tabs.push(ThemeSurface::Muted(theme, &label).to_string());
            }
        }
        let zoom = if bars.zoomed {
            if theme.color {
                format!("  {}zoom\x1b[0m", p.gold)
            } else {
                "  zoom".to_owned()
            }
        } else {
            String::new()
        };
        let left = format!(
            "{} {}{zoom}",
            tabs.join(" "),
            ThemeSurface::Muted(theme, "+")
        );
        let right = match bars.free_bytes {
            Some(bytes) => ThemeSurface::Muted(
                theme,
                &format!("{:.1} GiB free", f64::from(ByteSize(bytes))),
            )
            .to_string(),
            None => String::new(),
        };
        let used = usize::from(TextMeasure(&left)) + usize::from(TextMeasure(&right));
        let gap = bars.width.saturating_sub(used).max(2);
        let tab_line = format!("{left}{}{right}", " ".repeat(gap));
        let tab_strip = format!("{:.*}", bars.width, TextMeasure(&tab_line));

        let nav = ThemeSurface::Muted(theme, "←  →  ↻").to_string();
        let scheme = VmuxRoute::SCHEME_PREFIX;
        let url = match bars.panel {
            CockpitPanel::Spaces => {
                let branch = bars
                    .worktrees
                    .get(bars.selection.worktree_index)
                    .and_then(|(_, wt)| wt.branch.as_deref())
                    .unwrap_or("current");
                format!("{scheme}spaces/{branch}")
            }
            CockpitPanel::Actions => {
                let slug = CockpitAction::from(bars.selection)
                    .as_ref()
                    .to_ascii_lowercase()
                    .replace(' ', "-");
                format!("{scheme}commands/{slug}")
            }
            CockpitPanel::Themes => {
                format!(
                    "{scheme}settings/appearance?theme={}",
                    bars.mode.theme.as_ref()
                )
            }
        };
        let theme_right = format!(
            "{} {}",
            Theme::from((bars.mode.theme, theme.color)),
            ThemeSurface::Muted(theme, bars.mode.theme.as_ref())
        );
        let nav_w = usize::from(TextMeasure(&nav));
        let right_w = usize::from(TextMeasure(&theme_right));
        let addr_w = bars.width.saturating_sub(nav_w + right_w + 6).max(16);
        let url_text = if theme.color {
            format!("\x1b[38;2;{};{};{}m  {url}\x1b[0m", p.fg.0, p.fg.1, p.fg.2)
        } else {
            format!("  {url}")
        };
        let addr = surface_row(&url_text, addr_w);
        [tab_strip, format!("{nav}   {addr}   {theme_right}")]
    }
}

impl From<CockpitBars<'_>> for String {
    fn from(bars: CockpitBars<'_>) -> Self {
        let theme = Theme::from(bars.mode);
        let p = theme.palette;
        let text_fg = |s: &str| {
            if theme.color {
                format!("\x1b[38;2;{};{};{}m{s}\x1b[0m", p.fg.0, p.fg.1, p.fg.2)
            } else {
                s.to_owned()
            }
        };
        let text = if bars.leader_active {
            let lead = if theme.color {
                format!(
                    "\x1b[1;38;2;{};{};{}mCtrl+b\x1b[0m",
                    p.gold.0, p.gold.1, p.gold.2
                )
            } else {
                "Ctrl+b".to_owned()
            };
            format!(
                "{lead}  {}",
                text_fg("h/l pane · o next · z zoom · s sidebar · n/p tab · 1-3 jump · esc cancel")
            )
        } else if let Some(notice) = bars.status_notice {
            if theme.color {
                format!("{}!\x1b[0m {}{notice}\x1b[0m", p.gold, p.gold)
            } else {
                format!("! {notice}")
            }
        } else {
            format!(
                "{} {}  {} {}  {} {}  {} {}  {} {}  {} {}",
                text_fg("Ctrl+b"),
                ThemeSurface::Muted(theme, "h/l/o/z/s"),
                text_fg("Tab/1-3"),
                ThemeSurface::Muted(theme, "pane"),
                text_fg("↑↓"),
                ThemeSurface::Muted(theme, "move"),
                text_fg("←→"),
                ThemeSurface::Muted(theme, "tab"),
                text_fg("t"),
                ThemeSurface::Muted(theme, "theme"),
                text_fg("↵/q"),
                ThemeSurface::Muted(theme, "run/quit")
            )
        };
        format!("{:.*}", bars.width, TextMeasure(&text))
    }
}

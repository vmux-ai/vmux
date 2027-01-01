use std::fmt::Write as _;
use std::mem;
use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_window::PrimaryWindow;
#[cfg(test)]
use vmux_api::space::{ProjectRow, ProjectRowKind};
use vmux_contract::event::TermResizeEvent;
#[cfg(test)]
use vmux_contract::event::TerminalViewportState;
use vmux_ecs::UiEvent;
use vmux_shell::pane::SynchronizePanes;
use vmux_shell::settings::LayoutSettings;
#[cfg(test)]
use vmux_shell::state::LayoutUiState;
use vmux_shortcut::PendingPrefix;

use crate::input::TuiCopyModeState;
use crate::platform::TerminalFrameWritten;
#[cfg(test)]
use crate::session::PaneDragTarget;
use crate::session::{
    CommandPromptModal, PaneResizeDrag, SidebarResizeDrag, SpacePickerModal, TuiDisplay,
};
use crate::terminal::TerminalDriver;
use crate::theme::Theme;
#[cfg(test)]
use crate::theme::{AnsiFgBg, BarPosition, ThemePreset};
use crate::tty_session::{DegradedFrame, TtySessionProfile};
#[cfg(test)]
use crate::world::SplitAxis;
use crate::world::{Divider, LayoutProjection, PaneRect, Rect, TerminalPtySize};

use bars::{LeaderOverlay, TabBarPainted};
use buffer_picker::CopyModePromptRenderer;
use command_prompt::PromptLineFormat;
use dividers::DividersCanvas;
#[cfg(test)]
use frame::FrameCanvas;
#[cfg(test)]
use layout::SIDEBAR_MIN_WIDTH;
pub(crate) use layout::{ClampedSidebarWidth, FrameLayout, FrameRects};
use layout::{MIN_COLS, MIN_ROWS, TooSmallFrame};
use overlays::RenderOverlaysPlugin;
use panes::PanesRendered;
#[cfg(test)]
use panes::VisibleTermLine;
pub(crate) use sidebar::SanitizedTerminalText;
use sidebar::SidebarCanvas;
use space_switcher::SpaceSwitcherCanvas;
use status_bar::StatusBarCanvas;

mod bars;
mod boxed_pane;
mod buffer_picker;
mod command_prompt;
mod dividers;
#[cfg(test)]
pub(crate) mod frame;
mod layout;
mod overlays;
mod pane_query;
mod pane_tree;
mod panes;
mod projection;
mod sidebar;
mod sidebar_panes;
mod sidebar_projects;
mod space_switcher;
mod split_layout;
mod status_bar;
mod term_line;
mod tree_picker;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum TuiRenderSet {
    Prepare,
    Compose,
    Overlays,
    Finish,
    Flush,
}

pub(crate) struct TuiRenderPlugin;

impl Plugin for TuiRenderPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(RenderOverlaysPlugin)
            .configure_sets(
                Last,
                (
                    TuiRenderSet::Prepare,
                    TuiRenderSet::Compose,
                    TuiRenderSet::Overlays,
                    TuiRenderSet::Finish,
                    TuiRenderSet::Flush,
                )
                    .chain(),
            )
            .add_systems(
                Last,
                (
                    sync_panes.in_set(TuiRenderSet::Prepare),
                    (compose_base, compose_space_picker)
                        .chain()
                        .in_set(TuiRenderSet::Compose),
                    finish_frame.in_set(TuiRenderSet::Finish),
                    flush.in_set(TuiRenderSet::Flush),
                ),
            );
    }
}

#[derive(Component, Clone, Debug, Default)]
pub struct HitMap {
    pub tab_row: Option<u16>,
    pub tab_ranges: Vec<(u16, u16, String)>,
    pub new_tab_range: Option<(u16, u16)>,
    pub sidebar_space_header_row: Option<u16>,
    pub sidebar_project_rows: Vec<(u16, String)>,
    pub sidebar_add_project_row: Option<u16>,
    pub sidebar_pane_rows: Vec<(u16, Entity, Option<Entity>)>,
    pub sidebar_files_row: Option<u16>,
    pub sidebar_settings_row: Option<u16>,
    pub sidebar_x_end: u16,
    pub dividers: Vec<Divider>,
    pub settings_modal_rect: Option<Rect>,
    pub settings_split_x: u16,
    pub settings_section_rows: Vec<(u16, usize)>,
    pub settings_field_rows: Vec<(u16, usize)>,
    pub nav_modal_rect: Option<Rect>,
    pub nav_center_x: u16,
    pub nav_preview_x: u16,
    pub nav_parent_rows: Vec<(u16, usize)>,
    pub nav_center_rows: Vec<(u16, usize)>,
}

#[derive(Component, Default)]
pub(crate) struct RenderedFrame {
    pub content: String,
    pub full_clear: bool,
    pub pending_flush: bool,
}

#[derive(Component, Default)]
pub(crate) struct FramePass {
    pub active: bool,
    pub too_small: bool,
    pub now: Option<Instant>,
    pub ws: Rect,
    pub bar_hidden: bool,
    pub leader: bool,
    pub has_overlay: bool,
    pub cursor_pos: Option<(u16, u16)>,
    pub theme: Option<Theme>,
    pub content: String,
}

fn sync_panes(
    mut windows: Query<(&TuiDisplay, &mut FramePass), With<PrimaryWindow>>,
    layout_settings: Query<&LayoutSettings>,
    projection: LayoutProjection,
    pty_sizes: Query<&TerminalPtySize>,
    existing_rects: Query<Entity, With<PaneRect>>,
    mut commands: Commands,
) {
    let Ok((display, mut pass)) = windows.single_mut() else {
        return;
    };
    let now = Instant::now();
    if !display.full_clear
        && now.saturating_duration_since(display.last_render) < Duration::from_millis(16)
    {
        pass.active = false;
        return;
    }
    pass.active = true;
    pass.now = Some(now);
    let ui = projection.layout_ui().unwrap_or_default();
    let (sidebar_open, header_open) = ui
        .layout
        .map_or((true, true), |l| (l.side_sheet_open, l.header_open));
    let layout = FrameLayout {
        cols: display.cols,
        rows: display.rows,
    };
    let workspace = FrameRects::from((
        layout,
        sidebar_open,
        header_open,
        display.bar_position,
        display.sidebar_width,
    ))
    .2;
    let pane_gap = layout_settings
        .iter()
        .next()
        .is_some_and(|settings| settings.pane.gap > 0.0);
    let panes = if layout.cols < MIN_COLS || layout.rows < MIN_ROWS {
        Vec::new()
    } else {
        projection.pane_views(workspace, pane_gap).0
    };
    for view in &panes {
        if let Some(terminal) = view.terminal {
            let size = TerminalPtySize::from((view.rect, pane_gap));
            if pty_sizes.get(terminal).ok().copied() != Some(size) {
                commands.entity(terminal).insert(size);
                commands.trigger(UiEvent {
                    page: terminal,
                    payload: TermResizeEvent {
                        char_width: 1.0,
                        char_height: 1.0,
                        viewport_width: f32::from(size.0),
                        viewport_height: f32::from(size.1),
                    },
                });
            }
        }
    }
    for entity in &existing_rects {
        if !panes.iter().any(|p| p.pane == entity) {
            commands.entity(entity).remove::<PaneRect>();
        }
    }
    for view in &panes {
        commands.entity(view.pane).insert(PaneRect {
            rect: view.rect,
            terminal: view.terminal,
            focused: view.focused,
        });
    }
}

fn compose_base(
    mut windows: Query<
        (
            &TuiDisplay,
            &mut HitMap,
            &mut FramePass,
            &SidebarResizeDrag,
            &PaneResizeDrag,
        ),
        With<PrimaryWindow>,
    >,
    layout_settings: Query<&LayoutSettings>,
    projection: LayoutProjection,
    prefixes: Query<&PendingPrefix>,
    sync_panes: Query<(), With<SynchronizePanes>>,
) {
    let Ok((display, mut hit_map, mut pass, sidebar_drag, pane_drag)) = windows.single_mut() else {
        return;
    };
    if !pass.active {
        return;
    }
    let palette = (!display.explicit_theme)
        .then(|| projection.terminal_palette())
        .flatten();
    let theme = palette.map_or_else(
        || Theme::from((display.theme, display.color)),
        |p| Theme::from((display.theme, p, display.color)),
    );
    let layout = FrameLayout {
        cols: display.cols,
        rows: display.rows,
    };
    if layout.cols < MIN_COLS || layout.rows < MIN_ROWS {
        pass.too_small = true;
        pass.content = String::from(TooSmallFrame { layout, theme });
        *hit_map = HitMap::default();
        return;
    }
    let mut ui = projection.layout_ui().unwrap_or_default();
    projection.enrich_side_sheet_titles(&mut ui);
    let (side_open, head_open) = ui
        .layout
        .map_or((true, true), |l| (l.side_sheet_open, l.header_open));
    let FrameRects(side_r, bar_r, ws) = FrameRects::from((
        layout,
        side_open,
        head_open,
        display.bar_position,
        display.sidebar_width,
    ));
    let pane_gap = layout_settings
        .iter()
        .next()
        .is_some_and(|s| s.pane.gap > 0.0);
    let (panes, dividers, _) = projection.pane_views(ws, pane_gap);
    let sync = projection
        .active_tab()
        .is_some_and(|tab| sync_panes.contains(tab));
    let leader = prefixes.iter().any(|prefix| prefix.accepted.is_some());
    let mut out = String::with_capacity(usize::from(display.cols) * usize::from(display.rows) * 3);
    let mut hits = HitMap {
        dividers: dividers.clone(),
        ..HitMap::default()
    };
    out.push_str("\x1b[?2026h\x1b[?25l\x1b[0m");
    if let Some(side) = side_r {
        () = <()>::from(SidebarCanvas {
            out: &mut out,
            theme,
            rect: side,
            ui: &ui,
            dragging: sidebar_drag.active.is_some(),
            hits: &mut hits,
        });
    }
    if let Some(bar) = bar_r {
        let zoomed = projection.is_zoomed();
        let _ = TabBarPainted::from((&mut out, theme, bar, &ui, zoomed, sync, &mut hits));
        let sr = Rect {
            x: bar.x,
            y: display.rows.max(1),
            w: bar.w,
            h: 1,
        };
        () = <()>::from(StatusBarCanvas {
            out: &mut out,
            theme,
            rect: sr,
            ui: &ui,
            panes: &panes,
            leader,
            synchronized: sync,
        });
    }
    let PanesRendered(cursor_pos) =
        PanesRendered::from((&mut out, theme, panes.as_slice(), pane_gap, true));
    if !pane_gap {
        let foc = panes.iter().find(|p| p.focused).map(|p| p.rect);
        let divs = DividersCanvas(ws, &dividers, foc, &pane_drag.targets, theme);
        out.push_str(&String::from(divs));
    }
    *hit_map = hits;
    pass.too_small = false;
    pass.ws = ws;
    pass.bar_hidden = bar_r.is_none();
    pass.leader = leader;
    pass.has_overlay = false;
    pass.cursor_pos = cursor_pos;
    pass.theme = Some(theme);
    pass.content = out;
}

fn compose_space_picker(
    mut windows: Query<&mut FramePass, With<PrimaryWindow>>,
    projection: LayoutProjection,
    space_pickers: Query<&SpacePickerModal>,
) {
    let Ok(mut pass) = windows.single_mut() else {
        return;
    };
    if !pass.active || pass.too_small {
        return;
    }
    let Some(theme) = pass.theme else {
        return;
    };
    let Some(picker) = space_pickers.iter().next() else {
        return;
    };
    let mut ui = projection.layout_ui().unwrap_or_default();
    projection.enrich_side_sheet_titles(&mut ui);
    let ws = pass.ws;
    () = <()>::from(SpaceSwitcherCanvas {
        out: &mut pass.content,
        theme,
        ws,
        ui: &ui,
        picker,
    });
    pass.has_overlay = true;
}

fn finish_frame(
    mut windows: Query<
        (
            &mut TuiDisplay,
            &mut RenderedFrame,
            &mut FramePass,
            &TuiCopyModeState,
        ),
        With<PrimaryWindow>,
    >,
    command_prompts: Query<&CommandPromptModal>,
) {
    let Ok((mut display, mut rendered, mut pass, copy_state)) = windows.single_mut() else {
        return;
    };
    if !pass.active {
        return;
    }
    pass.active = false;
    let now = pass.now.take().unwrap_or_else(Instant::now);
    if !pass.too_small
        && let Some(theme) = pass.theme
    {
        if let Some(prompt) = command_prompts.iter().next() {
            pass.content.push_str(&String::from(PromptLineFormat {
                modal: prompt,
                cols: display.cols,
                rows: display.rows,
                theme,
            }));
            pass.has_overlay = true;
        } else if let Some(prompt) = copy_state.parser.prompt.as_ref() {
            pass.content.push_str(&String::from(CopyModePromptRenderer {
                prompt,
                cols: display.cols,
                rows: display.rows,
                theme,
            }));
            pass.has_overlay = true;
        } else if pass.bar_hidden && pass.leader {
            pass.content.push_str(&String::from(LeaderOverlay {
                theme,
                cols: display.cols,
                rows: display.rows,
            }));
        }
        if !pass.has_overlay
            && let Some((cy, cx)) = pass.cursor_pos
        {
            let _ = write!(pass.content, "\x1b[{cy};{cx}H\x1b[?25h");
        }
        pass.content.push_str("\x1b[?2026l");
    }
    let frame = mem::take(&mut pass.content);
    display.last_render = now;
    if !display.full_clear && frame == rendered.content {
        rendered.pending_flush = false;
    } else {
        rendered.full_clear = display.full_clear;
        display.full_clear = false;
        rendered.content = frame;
        rendered.pending_flush = true;
    }
}

fn flush(
    drivers: Query<&TerminalDriver>,
    profiles: Query<&TtySessionProfile>,
    mut frames: Query<&mut RenderedFrame, With<PrimaryWindow>>,
) {
    if drivers.is_empty() {
        return;
    }
    let profile = profiles.iter().next();
    for mut frame in &mut frames {
        if frame.pending_flush {
            if let Some(profile) = profile {
                let degraded = DegradedFrame::from((frame.content.as_str(), profile));
                let _ = TerminalFrameWritten::from((frame.full_clear, degraded.0.as_str()));
            } else {
                let _ = TerminalFrameWritten::from((frame.full_clear, frame.content.as_str()));
            }
            frame.full_clear = false;
            frame.pending_flush = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use vmux_api::terminal::{TermColor, TermLine, TermSpan};

    use super::*;

    #[test]
    fn small_terminal_fits_physical_bounds_and_shows_resize_message_when_tiny() {
        let FrameRects(side, bar, ws) = FrameRects::from((
            FrameLayout { cols: 50, rows: 13 },
            true,
            true,
            BarPosition::Bottom,
            None,
        ));
        assert!(side.is_none());
        let bar = bar.unwrap();
        assert!(bar.x + bar.w - 1 <= 50);
        assert!(ws.x + ws.w - 1 <= 50);
        assert!(ws.y + ws.h - 1 <= 13);
        assert!(bar.y < 13);
        let ui = LayoutUiState::default();
        let (frame, _) = FrameCanvas { cols: 18, rows: 5 }.build(
            (&ui, &[], &[]),
            (BarPosition::Bottom, None, false, &[]),
            (ThemePreset::default(), None, false),
            (false, false, false),
            frame::FrameOverlays::default(),
        );
        assert!(frame.contains("Resize terminal"));
    }

    #[test]
    fn visible_line_renders_scroll_top_history_when_scrolled_up() {
        let line = |text: &str| TermLine {
            spans: vec![TermSpan {
                col: 0,
                grid_cols: text.len() as u16,
                text: text.to_owned(),
                fg: TermColor::Default,
                bg: TermColor::Default,
                flags: 0,
                underline_color: None,
            }],
            links: Vec::new(),
        };
        let viewport = TerminalViewportState {
            total_rows: 100,
            first_row: 10,
            rows: vec![
                (12, line("history-12")),
                (98, line("tail-98")),
                (99, line("tail-99")),
            ],
            ..Default::default()
        };
        assert_eq!(
            VisibleTermLine::from((&viewport, 0, 2, None))
                .0
                .unwrap()
                .spans[0]
                .text,
            "tail-98"
        );
        assert_eq!(
            VisibleTermLine::from((&viewport, 0, 2, Some(12)))
                .0
                .unwrap()
                .spans[0]
                .text,
            "history-12"
        );
    }

    #[test]
    fn split_dividers_highlight_focused_pane_corner_junctions_cleanly() {
        let ws = Rect {
            x: 1,
            y: 1,
            w: 40,
            h: 20,
        };
        let split_v = Entity::from_bits(1);
        let split_h = Entity::from_bits(2);
        let left_pane = Entity::from_bits(3);
        let right_split = Entity::from_bits(4);
        let top_right = Entity::from_bits(5);
        let bottom_right = Entity::from_bits(6);
        let dividers = [
            Divider {
                split: split_v,
                previous: left_pane,
                next: right_split,
                axis: SplitAxis::Vertical,
                x: 20,
                y: 1,
                len: 20,
                avail_span: 39,
                pair_span: 39,
                visible: true,
            },
            Divider {
                split: split_h,
                previous: top_right,
                next: bottom_right,
                axis: SplitAxis::Horizontal,
                x: 21,
                y: 10,
                len: 20,
                avail_span: 19,
                pair_span: 19,
                visible: true,
            },
        ];
        let focused = Some(Rect {
            x: 21,
            y: 11,
            w: 20,
            h: 10,
        });
        let theme = Theme::from((ThemePreset::Nord, true));
        let out = String::from(DividersCanvas(ws, &dividers, focused, &[], theme));
        let p = theme.palette;
        let expected_corner = format!(
            "\x1b[10;20H{}",
            String::from(AnsiFgBg(theme, p.primary, p.bg, "┌"))
        );
        assert!(out.contains(&expected_corner));

        let left_focused = Some(Rect {
            x: 1,
            y: 1,
            w: 19,
            h: 20,
        });
        let left_out = String::from(DividersCanvas(ws, &dividers, left_focused, &[], theme));
        let expected_straight = format!(
            "\x1b[10;20H{}",
            String::from(AnsiFgBg(theme, p.primary, p.bg, "│"))
        );
        assert!(left_out.contains(&expected_straight));

        let dragged = [PaneDragTarget {
            split: split_v,
            previous: left_pane,
            next: right_split,
            axis: SplitAxis::Vertical,
            start_pos: 20,
            avail_span: 39,
            min_cells: 4,
            total_weight: 2.0,
            previous_grow: 1.0,
            next_grow: 1.0,
        }];
        let dragged_out = String::from(DividersCanvas(ws, &dividers, focused, &dragged, theme));
        let expected_dragged = format!(
            "\x1b[5;20H{}",
            String::from(AnsiFgBg(theme, p.gold, p.bg, "│"))
        );
        assert!(dragged_out.contains(&expected_dragged));
    }

    #[test]
    fn sidebar_width_respects_custom_clamped_value_and_highlights_drag_edge() {
        let FrameRects(side, _, ws) = FrameRects::from((
            FrameLayout {
                cols: 120,
                rows: 30,
            },
            true,
            true,
            BarPosition::Top,
            Some(40),
        ));
        let side = side.unwrap();
        assert_eq!(side.w, 40);
        assert_eq!(ws.x, 41);
        assert_eq!(ws.w, 80);

        let FrameRects(narrow, _, _) = FrameRects::from((
            FrameLayout {
                cols: 120,
                rows: 30,
            },
            true,
            true,
            BarPosition::Top,
            Some(4),
        ));
        assert_eq!(narrow.unwrap().w, SIDEBAR_MIN_WIDTH);

        let FrameRects(wide, _, ws_wide) = FrameRects::from((
            FrameLayout {
                cols: 120,
                rows: 30,
            },
            true,
            true,
            BarPosition::Top,
            Some(110),
        ));
        assert_eq!(wide.unwrap().w, 60);
        assert_eq!(ws_wide.w, 60);

        let ui = LayoutUiState::default();
        let theme = Theme::from((ThemePreset::Nord, true));
        let p = theme.palette;
        let (frame, hits) = FrameCanvas {
            cols: 120,
            rows: 30,
        }
        .build(
            (&ui, &[], &[]),
            (BarPosition::Top, Some(32), true, &[]),
            (ThemePreset::Nord, None, true),
            (false, false, false),
            frame::FrameOverlays::default(),
        );
        assert_eq!(hits.sidebar_x_end, 32);
        let expected_edge = format!(
            "\x1b[1;32H{}",
            String::from(AnsiFgBg(theme, p.gold, p.header, "│"))
        );
        assert!(frame.contains(&expected_edge));
    }

    #[test]
    fn sidebar_clips_overflowing_project_hits_above_footer_rows() {
        let mut ui = LayoutUiState::default();
        ui.projects.projects = (0..8)
            .map(|idx| ProjectRow {
                path: format!("/tmp/project-{idx}"),
                label: format!("project-{idx}"),
                display_path: format!("project-{idx}"),
                depth: 0,
                kind: ProjectRowKind::Project,
                ..Default::default()
            })
            .collect();
        let (_, hits) = FrameCanvas { cols: 100, rows: 8 }.build(
            (&ui, &[], &[]),
            (BarPosition::Top, None, false, &[]),
            (ThemePreset::Nord, None, false),
            (false, false, false),
            frame::FrameOverlays::default(),
        );
        let files_row = hits.sidebar_files_row.expect("files footer row must exist");
        let settings_row = hits
            .sidebar_settings_row
            .expect("settings footer row must exist");
        assert!(files_row < settings_row);
        assert!(
            hits.sidebar_project_rows
                .iter()
                .all(|(row, _)| *row < files_row)
        );
        assert!(
            hits.sidebar_add_project_row
                .is_none_or(|row| row < files_row)
        );
    }
}

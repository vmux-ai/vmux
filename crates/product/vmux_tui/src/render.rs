use std::time::{Duration, Instant};

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
#[cfg(test)]
use vmux_api::space::{ProjectRow, ProjectRowKind};
use vmux_ecs::event::TermResizeEvent;
#[cfg(test)]
use vmux_ecs::event::TerminalViewportState;
use vmux_ecs::{Order, UiEvent, UiState};
use vmux_layout::settings::LayoutSettings;
#[cfg(test)]
use vmux_layout::state::LayoutUiState;
use vmux_setting::Settings;
use vmux_setting::state::SettingsUiState;
use vmux_shortcut::PendingPrefix;
use vmux_terminal::{PasteBuffer, PasteBufferContent};

use crate::input::{TuiCopyModePrompt, TuiCopyModeState};
use crate::navigator::FileNavigator;
use crate::platform::{Host, TuiPlatform};
#[cfg(test)]
use crate::session::PaneDragTarget;
use crate::session::{
    CommandPromptModal, FindWindowModal, PaneResizeDrag, PasteBufferPickerModal, RenameTabModal,
    SidebarResizeDrag, SpacePickerModal, TreePickerModal, TuiDisplay,
};
use crate::settings::SettingsModal;
use crate::terminal::TerminalDriver;
#[cfg(test)]
use crate::theme::{BarPosition, Theme, ThemePreset};
use crate::tty_session::{DegradedFrame, TtySessionProfile};
#[cfg(test)]
use crate::world::SplitAxis;
use crate::world::{
    Divider, LayoutProjection, PaneRect, PowerOverlayState, Rect, TerminalPtySize,
    WorkspaceTreeQuery, WorkspaceWindowQuery,
};

use frame::{FrameCanvas, FrameOverlays, FramePowerOverlays};

#[cfg(test)]
use dividers::DividersCanvas;
pub(crate) use layout::FrameLayout;
#[cfg(test)]
use layout::SIDEBAR_MIN_WIDTH;
#[cfg(test)]
use panes::PanesCanvas;
pub(crate) use sidebar::SanitizedTerminalText;

mod bars;
mod boxed_pane;
mod buffer_picker;
mod command_prompt;
mod dividers;
pub(crate) mod frame;
mod layout;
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

pub(crate) struct TuiRenderPlugin;

impl Plugin for TuiRenderPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Last, (compose, flush).chain());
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

type SurfaceWindow<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut TuiDisplay,
        &'static mut HitMap,
        &'static mut RenderedFrame,
        &'static SidebarResizeDrag,
        &'static PaneResizeDrag,
        &'static TuiCopyModeState,
    ),
    With<PrimaryWindow>,
>;

#[derive(SystemParam)]
struct RenderPowerOverlays<'w, 's> {
    state: PowerOverlayState<'w, 's>,
    tree: WorkspaceTreeQuery<'w, 's>,
    windows: WorkspaceWindowQuery<'w, 's>,
    tree_pickers: Query<'w, 's, &'static TreePickerModal>,
    find_windows: Query<'w, 's, &'static FindWindowModal>,
    rename_tabs: Query<'w, 's, &'static RenameTabModal>,
}

impl RenderPowerOverlays<'_, '_> {
    fn snapshot(&self) -> FramePowerOverlays {
        FramePowerOverlays {
            synchronized: self.state.is_synchronized(),
            display_panes: self.state.active_display_panes(),
            tree_picker: self
                .tree_pickers
                .iter()
                .next()
                .map(|modal| (modal.selected, self.tree.entries(&modal.collapsed))),
            find_window: self.find_windows.iter().next().map(|modal| {
                (
                    modal.query.clone(),
                    modal.selected,
                    self.windows.entries(&modal.query),
                )
            }),
            rename_tab: self
                .rename_tabs
                .iter()
                .next()
                .map(|modal| modal.draft.clone()),
        }
    }
}

#[derive(SystemParam)]
struct TuiPaneSync<'w, 's> {
    pty_sizes: Query<'w, 's, &'static TerminalPtySize>,
    existing_rects: Query<'w, 's, Entity, With<PaneRect>>,
    commands: Commands<'w, 's>,
}

impl TuiPaneSync<'_, '_> {
    fn sync(&mut self, panes: &[crate::world::PaneView], pane_gap: bool) {
        for view in panes {
            if let Some(terminal) = view.terminal {
                let size = view.rect.pty_size(pane_gap);
                if self.pty_sizes.get(terminal).ok().map(|s| (s.0, s.1)) != Some(size) {
                    self.commands
                        .entity(terminal)
                        .insert(TerminalPtySize(size.0, size.1));
                    self.commands.trigger(UiEvent {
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
        for entity in &self.existing_rects {
            if !panes.iter().any(|p| p.pane == entity) {
                self.commands.entity(entity).remove::<PaneRect>();
            }
        }
        for view in panes {
            self.commands.entity(view.pane).insert(PaneRect {
                rect: view.rect,
                terminal: view.terminal,
                focused: view.focused,
            });
        }
    }
}

#[derive(SystemParam)]
struct RenderOverlays<'w, 's> {
    power: RenderPowerOverlays<'w, 's>,
    space_pickers: Query<'w, 's, &'static SpacePickerModal>,
    command_prompts: Query<'w, 's, &'static CommandPromptModal>,
    buffer_pickers: Query<'w, 's, &'static PasteBufferPickerModal>,
    paste_buffers: Query<
        'w,
        's,
        (&'static Name, &'static Order, &'static PasteBufferContent),
        With<PasteBuffer>,
    >,
    settings_modals: Query<'w, 's, &'static SettingsModal>,
    settings_states: Query<'w, 's, &'static UiState<SettingsUiState>, With<Settings>>,
    navigators: Query<'w, 's, &'static FileNavigator>,
}

impl RenderOverlays<'_, '_> {
    fn snapshot<'a>(
        &'a self,
        copy_mode_prompt: Option<&'a TuiCopyModePrompt>,
    ) -> FrameOverlays<'a> {
        let settings_modal = self.settings_modals.iter().next().and_then(|modal| {
            let ui = self
                .settings_states
                .iter()
                .find_map(|s| vmux_ecs::UiStateOps(s).current().cloned())?;
            Some((modal, ui))
        });
        let buffer_picker = self.buffer_pickers.iter().next().map(|picker| {
            let rows = buffer_picker::PasteBufferRow::from_ordered(
                self.paste_buffers
                    .iter()
                    .map(|(name, order, content)| (order.0, name.as_str(), content.0.as_str())),
            );
            (picker, rows)
        });
        FrameOverlays {
            space_picker: self.space_pickers.iter().next(),
            command_prompt: self.command_prompts.iter().next(),
            copy_mode_prompt,
            buffer_picker,
            settings_modal,
            navigator: self.navigators.iter().next(),
            power: self.power.snapshot(),
        }
    }
}

fn compose(
    mut windows: SurfaceWindow,
    layout_settings: Res<LayoutSettings>,
    projection: LayoutProjection,
    overlays: RenderOverlays,
    mut pane_sync: TuiPaneSync,
    prefixes: Query<&PendingPrefix>,
) {
    let Ok((mut display, mut hit_map, mut rendered, sidebar_drag, pane_drag, copy_state)) =
        windows.single_mut()
    else {
        return;
    };
    let now = Instant::now();
    if !display.full_clear
        && now.saturating_duration_since(display.last_render) < Duration::from_millis(16)
    {
        return;
    }
    let mut ui = projection.layout_ui().unwrap_or_default();
    projection.enrich_side_sheet_titles(&mut ui);
    let (sidebar_open, header_open) = ui
        .layout
        .map_or((true, true), |l| (l.side_sheet_open, l.header_open));
    let layout = FrameLayout {
        cols: display.cols,
        rows: display.rows,
    };
    let workspace = layout
        .rects(
            sidebar_open,
            header_open,
            display.bar_position,
            display.sidebar_width,
        )
        .2;
    let pane_gap = layout_settings.pane.gap > 0.0;
    let (panes, dividers) = if layout.is_too_small() {
        (Vec::new(), Vec::new())
    } else {
        let (views, divs, _) = projection.pane_views(workspace, pane_gap);
        (views, divs)
    };
    pane_sync.sync(&panes, pane_gap);
    let palette = (!display.explicit_theme)
        .then(|| projection.terminal_palette())
        .flatten();
    let frame_overlays = overlays.snapshot(copy_state.parser.prompt.as_ref());
    let (frame, hits) = FrameCanvas {
        cols: display.cols,
        rows: display.rows,
    }
    .build(
        &ui,
        &panes,
        &dividers,
        display.bar_position,
        display.sidebar_width,
        sidebar_drag.active.is_some(),
        &pane_drag.targets,
        display.theme,
        palette,
        pane_gap,
        projection.is_zoomed(),
        display.color,
        prefixes.iter().any(|prefix| prefix.accepted.is_some()),
        frame_overlays,
    );
    *hit_map = hits;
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
    driver: Option<Res<TerminalDriver>>,
    profile: Option<Res<TtySessionProfile>>,
    mut frames: Query<&mut RenderedFrame, With<PrimaryWindow>>,
) {
    let Some(_driver) = driver else {
        return;
    };
    for mut frame in &mut frames {
        if frame.pending_flush {
            if let Some(profile) = profile.as_deref() {
                let degraded = DegradedFrame::from((frame.content.as_str(), profile));
                Host::write_frame(frame.full_clear, &degraded.0);
            } else {
                Host::write_frame(frame.full_clear, &frame.content);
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
        let (side, bar, ws) =
            FrameLayout { cols: 50, rows: 13 }.rects(true, true, BarPosition::Bottom, None);
        assert!(side.is_none());
        let bar = bar.unwrap();
        assert!(bar.x + bar.w - 1 <= 50);
        assert!(ws.x + ws.w - 1 <= 50);
        assert!(ws.y + ws.h - 1 <= 13);
        assert!(bar.y < 13);
        let ui = LayoutUiState::default();
        let (frame, _) = FrameCanvas { cols: 18, rows: 5 }.build(
            &ui,
            &[],
            &[],
            BarPosition::Bottom,
            None,
            false,
            &[],
            ThemePreset::default(),
            None,
            false,
            false,
            false,
            false,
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
            PanesCanvas::visible_line(&viewport, 0, 2, None)
                .unwrap()
                .spans[0]
                .text,
            "tail-98"
        );
        assert_eq!(
            PanesCanvas::visible_line(&viewport, 0, 2, Some(12))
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
        let mut out = String::new();
        let theme = Theme::new(ThemePreset::Nord, true);
        DividersCanvas {
            out: &mut out,
            theme,
        }
        .draw(ws, &dividers, focused, &[]);
        let p = theme.palette();
        let expected_corner = format!("\x1b[10;20H{}", theme.fg_bg(p.primary, p.bg, "┌"));
        assert!(out.contains(&expected_corner));

        let left_focused = Some(Rect {
            x: 1,
            y: 1,
            w: 19,
            h: 20,
        });
        let mut left_out = String::new();
        DividersCanvas {
            out: &mut left_out,
            theme,
        }
        .draw(ws, &dividers, left_focused, &[]);
        let expected_straight = format!("\x1b[10;20H{}", theme.fg_bg(p.primary, p.bg, "│"));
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
        let mut dragged_out = String::new();
        DividersCanvas {
            out: &mut dragged_out,
            theme,
        }
        .draw(ws, &dividers, focused, &dragged);
        let expected_dragged = format!("\x1b[5;20H{}", theme.fg_bg(p.gold, p.bg, "│"));
        assert!(dragged_out.contains(&expected_dragged));
    }

    #[test]
    fn sidebar_width_respects_custom_clamped_value_and_highlights_drag_edge() {
        let (side, _, ws) = FrameLayout {
            cols: 120,
            rows: 30,
        }
        .rects(true, true, BarPosition::Top, Some(40));
        let side = side.unwrap();
        assert_eq!(side.w, 40);
        assert_eq!(ws.x, 41);
        assert_eq!(ws.w, 80);

        let (narrow, _, _) = FrameLayout {
            cols: 120,
            rows: 30,
        }
        .rects(true, true, BarPosition::Top, Some(4));
        assert_eq!(narrow.unwrap().w, SIDEBAR_MIN_WIDTH);

        let (wide, _, ws_wide) = FrameLayout {
            cols: 120,
            rows: 30,
        }
        .rects(true, true, BarPosition::Top, Some(110));
        assert_eq!(wide.unwrap().w, 60);
        assert_eq!(ws_wide.w, 60);

        let ui = LayoutUiState::default();
        let theme = Theme::new(ThemePreset::Nord, true);
        let p = theme.palette();
        let (frame, hits) = FrameCanvas {
            cols: 120,
            rows: 30,
        }
        .build(
            &ui,
            &[],
            &[],
            BarPosition::Top,
            Some(32),
            true,
            &[],
            ThemePreset::Nord,
            None,
            false,
            false,
            true,
            false,
            frame::FrameOverlays::default(),
        );
        assert_eq!(hits.sidebar_x_end, 32);
        let expected_edge = format!("\x1b[1;32H{}", theme.fg_bg(p.gold, p.header, "│"));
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
            &ui,
            &[],
            &[],
            BarPosition::Top,
            None,
            false,
            &[],
            ThemePreset::Nord,
            None,
            false,
            false,
            false,
            false,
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

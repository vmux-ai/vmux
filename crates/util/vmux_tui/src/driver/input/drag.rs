use bevy::prelude::MessageWriter;
use bevy_cef::prelude::UiInput;
use vmux_api::space::ProjectActivateRequest;
use vmux_ecs::service::ServiceRequest;
use vmux_layout::SelectRequest;
use vmux_layout::event::{TabActivateRequest, TabCreateRequest};
use vmux_setting::AppSettings;

use super::MouseEvent;
use crate::navigator::NavigatorMode;
use crate::render::{HitMap, RenderedFrame};
use crate::session::{
    PaneDragTarget, PaneResizeDrag, PaneWeightResize, SidebarResizeDrag, TuiDisplay,
};
use crate::theme::ThemeStore;
use crate::world::{BootConfig, LayoutProjection, SplitAxis};

impl crate::session::TuiModals<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn handle_mouse(
        &mut self,
        mouse: &MouseEvent,
        display: &mut TuiDisplay,
        hits: &HitMap,
        sidebar_drag: &mut SidebarResizeDrag,
        pane_drag: &mut PaneResizeDrag,
        boot: &BootConfig,
        app_settings: &AppSettings,
        projection: &LayoutProjection,
        select_requests: &mut MessageWriter<SelectRequest>,
        service_requests: &mut MessageWriter<ServiceRequest>,
        pane_resizes: &mut MessageWriter<PaneWeightResize>,
    ) {
        if let Ok((nav_entity, mut nav)) = self.navigators.single_mut() {
            sidebar_drag.active = None;
            pane_drag.targets.clear();
            if mouse.button == 64 || mouse.button == 65 {
                nav.handle_scroll(if mouse.button == 64 { -1 } else { 1 });
            } else if mouse.pressed
                && mouse.button == 0
                && let Some(action) = nav.handle_click(mouse.col, mouse.row, hits)
            {
                self.apply_navigator_action(
                    nav_entity,
                    action,
                    display,
                    projection,
                    service_requests,
                );
            }
            display.full_clear = true;
            return;
        }
        let settings_state = (!self.settings_modals.is_empty()).then(|| self.settings_state());
        if let Some(state) = settings_state
            && let Ok((modal_entity, mut modal)) = self.settings_modals.single_mut()
        {
            sidebar_drag.active = None;
            pane_drag.targets.clear();
            if mouse.button == 64 || mouse.button == 65 {
                modal.handle_scroll(if mouse.button == 64 { -1 } else { 1 }, &state);
                display.full_clear = true;
            } else if mouse.pressed && mouse.button == 0 {
                let (close, mutation) = modal.handle_click(mouse.col, mouse.row, hits, &state);
                if let Some(mutation) = mutation {
                    self.apply_settings_mutation(mutation, display, boot, projection);
                }
                if close {
                    self.commands.entity(modal_entity).despawn();
                }
                display.full_clear = true;
            }
            return;
        }
        if !self.space_pickers.is_empty() {
            sidebar_drag.active = None;
            pane_drag.targets.clear();
            return;
        }
        if (sidebar_drag.active.is_some() || !pane_drag.targets.is_empty())
            && self.handle_active_drag(
                mouse,
                display,
                sidebar_drag,
                pane_drag,
                boot,
                projection,
                pane_resizes,
            )
        {
            return;
        }
        if mouse.button == 64 || mouse.button == 65 {
            let pane_gap = app_settings.layout.pane.gap > 0.0;
            if let Some((_, pane)) = self.pane_at(mouse.col, mouse.row)
                && let Some(terminal) = pane.terminal
            {
                let delta = if mouse.button == 64 { -3 } else { 3 };
                let pane_rows = pane.rect.pty_size(pane_gap).1;
                self.scroll_terminal(terminal, delta, pane_rows, projection);
            }
            return;
        }
        if mouse.button & 32 != 0 {
            if display.focus_follows_mouse
                && (mouse.button & 3) == 3
                && let Some((entity, pane)) = self.pane_at(mouse.col, mouse.row)
                && !pane.focused
            {
                self.select_pane(entity, projection, select_requests);
            }
            return;
        }
        if mouse.pressed && mouse.button == 0 {
            self.handle_primary_click(
                mouse,
                display,
                hits,
                sidebar_drag,
                pane_drag,
                boot,
                projection,
                select_requests,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_active_drag(
        &self,
        mouse: &MouseEvent,
        display: &mut TuiDisplay,
        sidebar_drag: &mut SidebarResizeDrag,
        pane_drag: &mut PaneResizeDrag,
        boot: &BootConfig,
        projection: &LayoutProjection,
        pane_resizes: &mut MessageWriter<PaneWeightResize>,
    ) -> bool {
        let is_motion = (mouse.button & 32) != 0;
        let is_scroll = mouse.button == 64 || mouse.button == 65;
        if is_scroll {
            return true;
        }
        let released = !mouse.pressed || (is_motion && (mouse.button & 3) == 3);
        if released {
            if let Some(current) = sidebar_drag.active.take() {
                let width = if !mouse.pressed {
                    RenderedFrame::clamp_sidebar_width(display.cols, mouse.col)
                } else {
                    current
                };
                display.sidebar_width = Some(width);
                if !boot.isolated_config {
                    let _ = ThemeStore::save_sidebar_width(width);
                }
            }
            if !pane_drag.targets.is_empty() {
                if !mouse.pressed {
                    Self::emit_pane_drag_resizes(
                        mouse,
                        &pane_drag.targets,
                        projection,
                        pane_resizes,
                    );
                }
                pane_drag.targets.clear();
            }
            display.full_clear = true;
            return true;
        }
        if is_motion && (mouse.button & 3) == 0 {
            if sidebar_drag.active.is_some() {
                let width = RenderedFrame::clamp_sidebar_width(display.cols, mouse.col);
                sidebar_drag.active = Some(width);
                display.sidebar_width = Some(width);
            }
            if !pane_drag.targets.is_empty() {
                let applied = Self::emit_pane_drag_resizes(
                    mouse,
                    &pane_drag.targets,
                    projection,
                    pane_resizes,
                );
                if !applied {
                    pane_drag.targets.clear();
                }
            }
            return true;
        }
        sidebar_drag.active = None;
        pane_drag.targets.clear();
        false
    }

    fn emit_pane_drag_resizes(
        mouse: &MouseEvent,
        targets: &[PaneDragTarget],
        projection: &LayoutProjection,
        pane_resizes: &mut MessageWriter<PaneWeightResize>,
    ) -> bool {
        let mut any_valid = false;
        for &target in targets {
            if projection
                .split_weights(target.split, target.previous, target.next, target.axis)
                .is_none()
            {
                continue;
            }
            let (previous_grow, next_grow) = target.resized_weights(mouse.col, mouse.row);
            pane_resizes.write(PaneWeightResize {
                previous: target.previous,
                next: target.next,
                previous_grow,
                next_grow,
            });
            any_valid = true;
        }
        any_valid
    }

    fn start_pane_drag(
        mouse: &MouseEvent,
        hits: &HitMap,
        projection: &LayoutProjection,
        pane_drag: &mut PaneResizeDrag,
    ) -> bool {
        pane_drag.targets.clear();
        let mut has_vertical = false;
        let mut has_horizontal = false;
        for pass in 0..2 {
            if pass == 1 && !has_vertical && !has_horizontal {
                break;
            }
            for &div in &hits.dividers {
                match div.axis {
                    SplitAxis::Vertical if has_vertical => continue,
                    SplitAxis::Horizontal if has_horizontal => continue,
                    _ => {}
                }
                let matched = if pass == 0 {
                    div.hit(mouse.col, mouse.row)
                } else {
                    div.touches_junction(mouse.col, mouse.row)
                };
                if !matched {
                    continue;
                }
                let Some((previous_grow, next_grow, total_weight)) =
                    projection.split_weights(div.split, div.previous, div.next, div.axis)
                else {
                    continue;
                };
                let base_min = match (div.axis, div.visible) {
                    (SplitAxis::Vertical, true) => 4,
                    (SplitAxis::Vertical, false) => 6,
                    (SplitAxis::Horizontal, true) => 2,
                    (SplitAxis::Horizontal, false) => 4,
                };
                let min_cells = base_min.min((div.pair_span / 2).max(1));
                let start_pos = match div.axis {
                    SplitAxis::Vertical => mouse.col,
                    SplitAxis::Horizontal => mouse.row,
                };
                pane_drag.targets.push(PaneDragTarget {
                    split: div.split,
                    previous: div.previous,
                    next: div.next,
                    axis: div.axis,
                    start_pos,
                    avail_span: div.avail_span,
                    min_cells,
                    total_weight,
                    previous_grow,
                    next_grow,
                });
                match div.axis {
                    SplitAxis::Vertical => has_vertical = true,
                    SplitAxis::Horizontal => has_horizontal = true,
                }
            }
        }
        !pane_drag.targets.is_empty()
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_primary_click(
        &mut self,
        mouse: &MouseEvent,
        display: &mut TuiDisplay,
        hits: &HitMap,
        sidebar_drag: &mut SidebarResizeDrag,
        pane_drag: &mut PaneResizeDrag,
        boot: &BootConfig,
        projection: &LayoutProjection,
        select_requests: &mut MessageWriter<SelectRequest>,
    ) {
        if hits.sidebar_x_end > 0 && mouse.col == hits.sidebar_x_end {
            let width = RenderedFrame::clamp_sidebar_width(display.cols, hits.sidebar_x_end);
            sidebar_drag.active = Some(width);
            display.sidebar_width = Some(width);
            display.full_clear = true;
            return;
        }
        if Some(mouse.row) == hits.tab_row {
            for (start, end, id) in &hits.tab_ranges {
                if mouse.col >= *start && mouse.col < *end {
                    if let Some(webview) = projection.layout_entity() {
                        self.commands.trigger(UiInput {
                            webview,
                            payload: TabActivateRequest { tab_id: id.clone() },
                        });
                    }
                    display.full_clear = true;
                    return;
                }
            }
            if let Some((start, end)) = hits.new_tab_range
                && mouse.col >= start
                && mouse.col < end
            {
                if let Some(webview) = projection.layout_entity() {
                    self.commands.trigger(UiInput {
                        webview,
                        payload: TabCreateRequest,
                    });
                }
                display.full_clear = true;
                return;
            }
        }
        if hits.sidebar_x_end > 0 && mouse.col < hits.sidebar_x_end {
            self.handle_sidebar_click(mouse.row, display, hits, boot, projection, select_requests);
            return;
        }
        if Self::start_pane_drag(mouse, hits, projection, pane_drag) {
            display.full_clear = true;
            return;
        }
        if let Some((entity, pane)) = self.pane_at(mouse.col, mouse.row)
            && !pane.focused
        {
            self.select_pane(entity, projection, select_requests);
        }
    }

    fn handle_sidebar_click(
        &mut self,
        row: u16,
        display: &mut TuiDisplay,
        hits: &HitMap,
        boot: &BootConfig,
        projection: &LayoutProjection,
        select_requests: &mut MessageWriter<SelectRequest>,
    ) {
        if Some(row) == hits.sidebar_space_header_row {
            let ui = projection.layout_ui().unwrap_or_default();
            let active = ui
                .spaces
                .spaces
                .iter()
                .position(|space| space.is_active)
                .unwrap_or(0);
            self.open_space_picker(active, display);
            return;
        }
        for (hit_row, path) in &hits.sidebar_project_rows {
            if *hit_row == row {
                if let Some(webview) = projection.layout_entity() {
                    self.commands.trigger(UiInput {
                        webview,
                        payload: ProjectActivateRequest {
                            path: path.clone(),
                            branch: String::new(),
                            checkout: String::new(),
                            pane_id: None,
                        },
                    });
                }
                display.full_clear = true;
                return;
            }
        }
        if Some(row) == hits.sidebar_add_project_row {
            let dir = projection.active_project_dir(&boot.cwd);
            self.open_navigator(dir, NavigatorMode::PickProject, display);
            return;
        }
        if Some(row) == hits.sidebar_files_row {
            let dir = projection.active_project_dir(&boot.cwd);
            self.open_navigator(dir, NavigatorMode::Explore, display);
            return;
        }
        if Some(row) == hits.sidebar_settings_row {
            self.open_settings(display);
            return;
        }
        for (hit_row, entity) in &hits.sidebar_pane_rows {
            if *hit_row == row {
                self.select_pane(*entity, projection, select_requests);
                return;
            }
        }
    }
}

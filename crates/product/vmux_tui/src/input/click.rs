use bevy::prelude::MessageWriter;
use vmux_ecs::UiEvent;
use vmux_layout::SelectRequest;
use vmux_layout::event::{TabActivateRequest, TabCreateRequest};

use crate::render::{FrameRenderer, HitMap};
use crate::session::{PaneResizeDrag, SidebarResizeDrag, TuiDisplay, TuiModals};
use crate::world::{BootConfig, LayoutProjection};

use super::MouseEvent;

impl TuiModals<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn handle_primary_click(
        &mut self,
        mouse: &MouseEvent,
        display: &mut TuiDisplay,
        hits: &HitMap,
        sidebar_drag: &mut SidebarResizeDrag,
        pane_drag: &mut PaneResizeDrag,
        boot: &BootConfig,
        projection: &LayoutProjection,
        select_requests: &mut MessageWriter<SelectRequest>,
    ) -> bool {
        if hits.sidebar_x_end > 0 && mouse.col == hits.sidebar_x_end {
            let width = FrameRenderer::clamp_sidebar_width(display.cols, hits.sidebar_x_end);
            sidebar_drag.active = Some(width);
            display.sidebar_width = Some(width);
            display.full_clear = true;
            return true;
        }
        if Some(mouse.row) == hits.tab_row {
            for (start, end, id) in &hits.tab_ranges {
                if mouse.col >= *start && mouse.col < *end {
                    if let Some(webview) = projection.layout_entity() {
                        self.commands.trigger(UiEvent {
                            page: webview,
                            payload: TabActivateRequest { tab_id: id.clone() },
                        });
                    }
                    display.full_clear = true;
                    return true;
                }
            }
            if let Some((start, end)) = hits.new_tab_range
                && mouse.col >= start
                && mouse.col < end
            {
                if let Some(webview) = projection.layout_entity() {
                    self.commands.trigger(UiEvent {
                        page: webview,
                        payload: TabCreateRequest,
                    });
                }
                display.full_clear = true;
                return true;
            }
        }
        if hits.sidebar_x_end > 0 && mouse.col < hits.sidebar_x_end {
            self.handle_sidebar_click(mouse.row, display, hits, boot, projection, select_requests);
            return true;
        }
        if Self::start_pane_drag(mouse, hits, projection, pane_drag) {
            display.full_clear = true;
            return true;
        }
        if let Some((entity, pane)) = self.pane_at(mouse.col, mouse.row)
            && !pane.focused
        {
            self.select_pane(entity, None, projection, select_requests);
        }
        false
    }
}

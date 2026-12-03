use bevy::prelude::MessageWriter;

use crate::render::RenderedFrame;
use crate::session::{
    PaneDragTarget, PaneResizeDrag, PaneWeightResize, SidebarResizeDrag, TuiDisplay, TuiModals,
};
use crate::theme::ThemeStore;
use crate::world::{BootConfig, LayoutProjection};

use super::MouseEvent;

impl TuiModals<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn handle_active_drag(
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
}

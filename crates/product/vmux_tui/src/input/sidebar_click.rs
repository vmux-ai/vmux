use bevy::prelude::MessageWriter;
use bevy_cef::prelude::UiInput;
use vmux_api::space::ProjectActivateRequest;
use vmux_layout::SelectRequest;

use crate::navigator::NavigatorMode;
use crate::render::HitMap;
use crate::session::{TuiDisplay, TuiModals};
use crate::world::{BootConfig, LayoutProjection};

impl TuiModals<'_, '_> {
    pub(super) fn handle_sidebar_click(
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
        if Some(row) == hits.sidebar_files_row {
            let dir = projection.active_project_dir(&boot.cwd);
            self.open_navigator(dir, NavigatorMode::Explore, display);
            return;
        }
        if Some(row) == hits.sidebar_settings_row {
            self.open_settings(display);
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
        for (hit_row, entity) in &hits.sidebar_pane_rows {
            if *hit_row == row {
                self.select_pane(*entity, projection, select_requests);
                return;
            }
        }
    }
}

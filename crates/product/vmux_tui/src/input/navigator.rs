use bevy::ecs::entity::Entity;
use bevy::prelude::MessageWriter;
use bevy_cef::prelude::UiInput;
use vmux_api::protocol::ClientMessage;
use vmux_api::space::ProjectActivateRequest;
use vmux_ecs::UiEvent;
use vmux_ecs::event::TermScrollEvent;
use vmux_ecs::service::ServiceRequest;
use vmux_setting::event::SettingsEditRequest;

use crate::navigator::NavigatorAction;
use crate::session::{TuiDisplay, TuiModals};
use crate::world::{LayoutProjection, TerminalScrollTop};

impl TuiModals<'_, '_> {
    pub(super) fn apply_navigator_action(
        &mut self,
        nav_entity: Entity,
        action: NavigatorAction,
        display: &mut TuiDisplay,
        projection: &LayoutProjection,
        service_requests: &mut MessageWriter<ServiceRequest>,
    ) {
        self.commands.entity(nav_entity).try_despawn();
        display.modal_closed = true;
        match action {
            NavigatorAction::Close => {}
            NavigatorAction::CdTerminal(dir) => {
                let path = dir.to_string_lossy().into_owned();
                if !path.chars().any(char::is_control)
                    && let Some((terminal, pid)) = projection.focused_terminal()
                {
                    self.clear_terminal_scroll(terminal, projection);
                    service_requests.write(ServiceRequest(ClientMessage::ChangeProcessDirectory {
                        process_id: pid,
                        cwd: projection.terminal_cwd(terminal),
                        path,
                    }));
                }
            }
            NavigatorAction::ActivateProject(dir) => {
                if let Some(webview) = projection.layout_entity() {
                    self.commands.trigger(UiInput {
                        webview,
                        payload: ProjectActivateRequest {
                            path: dir.to_string_lossy().into_owned(),
                            branch: String::new(),
                            checkout: String::new(),
                            pane_id: None,
                        },
                    });
                }
            }
            NavigatorAction::SetSettingPath {
                setting_path,
                value,
            } => {
                let webview = self.ensure_settings_entity();
                self.commands.trigger(UiEvent {
                    page: webview,
                    payload: SettingsEditRequest {
                        path: setting_path,
                        draft: value.to_string_lossy().into_owned(),
                    },
                });
            }
        }
        display.full_clear = true;
    }

    pub(super) fn cd_focused(
        &mut self,
        projection: &LayoutProjection,
        path: String,
        service_requests: &mut MessageWriter<ServiceRequest>,
    ) {
        if let Some((terminal, pid)) = projection.focused_terminal() {
            if projection.terminal_scroll_top(terminal).is_some() {
                let total = projection.terminal_total_rows(terminal).unwrap_or(0);
                self.commands.entity(terminal).remove::<TerminalScrollTop>();
                self.commands.trigger(UiInput {
                    webview: terminal,
                    payload: TermScrollEvent {
                        top_row: total,
                        follow: true,
                    },
                });
            }
            service_requests.write(ServiceRequest(ClientMessage::ChangeProcessDirectory {
                process_id: pid,
                cwd: projection.terminal_cwd(terminal),
                path,
            }));
        }
    }
}

use bevy::ecs::entity::Entity;
use bevy::prelude::MessageWriter;
use bevy_cef::prelude::UiInput;
use vmux_api::protocol::ClientMessage;
use vmux_api::space::ProjectActivateRequest;
use vmux_ecs::service::ServiceRequest;
use vmux_setting::event::SettingsEditRequest;

use crate::navigator::{NavigatorAction, NavigatorKeys};
use crate::session::{TuiDisplay, TuiModals};
use crate::world::{BootConfig, LayoutProjection};

impl TuiModals<'_, '_> {
    pub(super) fn apply_navigator_action(
        &mut self,
        nav_entity: Entity,
        action: NavigatorAction,
        display: &mut TuiDisplay,
        projection: &LayoutProjection,
        service_requests: &mut MessageWriter<ServiceRequest>,
    ) {
        self.commands.entity(nav_entity).despawn();
        match action {
            NavigatorAction::Close => {}
            NavigatorAction::CdTerminal(dir) => {
                if let Some((terminal, pid)) = projection.focused_terminal() {
                    self.clear_terminal_scroll(terminal, projection);
                    let path = dir.to_string_lossy().into_owned();
                    if !path.chars().any(|ch| ch.is_control()) {
                        service_requests.write(ServiceRequest(
                            ClientMessage::ChangeProcessDirectory {
                                process_id: pid,
                                cwd: String::new(),
                                path,
                            },
                        ));
                    }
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
                self.commands.trigger(UiInput {
                    webview,
                    payload: SettingsEditRequest {
                        path: setting_path,
                        draft: value.to_string_lossy().into_owned(),
                    },
                });
            }
        }
        display.full_clear = true;
    }

    pub(crate) fn handle_modal_key(
        &mut self,
        bytes: &[u8],
        display: &mut TuiDisplay,
        boot: &BootConfig,
        projection: &LayoutProjection,
        service_requests: &mut MessageWriter<ServiceRequest>,
    ) -> Option<usize> {
        if let Ok((nav_entity, mut nav)) = self.navigators.single_mut() {
            let (consumed, action) = NavigatorKeys(&mut nav).handle_key(bytes);
            if let Some(action) = action {
                self.apply_navigator_action(
                    nav_entity,
                    action,
                    display,
                    projection,
                    service_requests,
                );
            }
            display.full_clear = true;
            return Some(consumed);
        }
        if !self.settings_modals.is_empty() {
            let state = self.settings_state();
            if let Ok((modal_entity, mut modal)) = self.settings_modals.single_mut() {
                let (consumed, close, mutation) = modal.close_requested_on_key(bytes, &state);
                if let Some(mutation) = mutation {
                    self.apply_settings_mutation(mutation, display, boot, projection);
                }
                if close {
                    self.commands.entity(modal_entity).despawn();
                }
                display.full_clear = true;
                return Some(consumed);
            }
        }
        self.handle_space_picker_key(bytes, display, projection)
    }
}

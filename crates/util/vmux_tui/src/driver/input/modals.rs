use std::path::PathBuf;

use bevy::ecs::entity::Entity;
use bevy::prelude::MessageWriter;
use bevy_cef::prelude::UiInput;
use vmux_api::protocol::ClientMessage;
use vmux_api::space::{ProjectActivateRequest, SpaceAttachRequest};
use vmux_ecs::event::TermScrollEvent;
use vmux_ecs::service::ServiceRequest;
use vmux_layout::SelectRequest;
use vmux_layout::event::SideSheetStackActivateRequest;
use vmux_setting::event::{SettingsEditRequest, SettingsFilterRequest, SettingsRequest};

use crate::driver::io::TuiFs;
use crate::navigator::{FileNavigator, NavigatorAction, NavigatorMode};
use crate::session::TuiDisplay;
use crate::settings::SettingsMutation;
use crate::theme::{ThemePreset, ThemeStore};
use crate::world::{BootConfig, LayoutProjection, TerminalScrollTop};

impl crate::session::TuiModals<'_, '_> {
    pub(crate) fn clear_terminal_scroll(
        &mut self,
        terminal: Entity,
        projection: &LayoutProjection,
    ) {
        if projection.terminal_scroll_top(terminal).is_none() {
            return;
        }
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

    pub(crate) fn scroll_terminal(
        &mut self,
        terminal: Entity,
        delta: i32,
        pane_rows: u16,
        projection: &LayoutProjection,
    ) {
        let Some(total_rows) = projection.terminal_total_rows(terminal) else {
            return;
        };
        let tail_top = total_rows.saturating_sub(u32::from(pane_rows));
        let current = projection.terminal_scroll_top(terminal).unwrap_or(tail_top);
        let next = if delta < 0 {
            current.saturating_sub(delta.unsigned_abs())
        } else {
            current.saturating_add(delta as u32).min(tail_top)
        };
        let follow = next >= tail_top;
        if follow {
            self.commands.entity(terminal).remove::<TerminalScrollTop>();
        } else {
            self.commands
                .entity(terminal)
                .insert(TerminalScrollTop(next));
        }
        self.commands.trigger(UiInput {
            webview: terminal,
            payload: TermScrollEvent {
                top_row: next,
                follow,
            },
        });
    }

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
                    let quoted = FileNavigator::shell_quote_path(&dir);
                    service_requests.write(ServiceRequest(ClientMessage::ProcessInput {
                        process_id: pid,
                        data: format!("cd {quoted}\r").into_bytes(),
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

    pub(super) fn apply_settings_mutation(
        &mut self,
        mutation: SettingsMutation,
        display: &mut TuiDisplay,
        boot: &BootConfig,
        projection: &LayoutProjection,
    ) {
        let webview = self.ensure_settings_entity();
        match mutation {
            SettingsMutation::Update { path, value } => {
                if path.ends_with(".color_scheme")
                    && let Some(preset) = value.as_str().and_then(ThemePreset::parse)
                {
                    display.theme = preset;
                    display.explicit_theme = true;
                    let _ = ThemeStore::save(preset);
                } else if path == "appearance.mode" {
                    display.explicit_theme = false;
                }
                self.commands.trigger(UiInput {
                    webview,
                    payload: SettingsRequest {
                        path,
                        value: value.into(),
                    },
                });
            }
            SettingsMutation::Edit { path, draft } => {
                self.commands.trigger(UiInput {
                    webview,
                    payload: SettingsEditRequest { path, draft },
                });
            }
            SettingsMutation::Filter { query } => {
                self.commands.trigger(UiInput {
                    webview,
                    payload: SettingsFilterRequest { query },
                });
            }
            SettingsMutation::OpenPathPicker { path, current } => {
                let start = if current.is_empty() {
                    projection.active_project_dir(&boot.cwd)
                } else if let Some(rest) = current.strip_prefix("~/") {
                    TuiFs::home_dir().join(rest)
                } else {
                    PathBuf::from(current)
                };
                self.commands.spawn(FileNavigator::open(
                    start,
                    NavigatorMode::PickSettingPath { setting_path: path },
                ));
            }
        }
    }

    pub(super) fn select_pane(
        &mut self,
        pane: Entity,
        projection: &LayoutProjection,
        select_requests: &mut MessageWriter<SelectRequest>,
    ) {
        if let Some(tab) = projection.active_tab() {
            select_requests.write(SelectRequest { root: tab, pane });
        }
        if let Some(webview) = projection.layout_entity()
            && let Some(stack) = projection.active_stack_of(pane)
        {
            self.commands.trigger(UiInput {
                webview,
                payload: SideSheetStackActivateRequest {
                    pane_id: pane.to_bits(),
                    stack_id: stack.to_bits(),
                },
            });
        }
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
            let (consumed, action) = nav.handle_key(bytes);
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

    fn handle_space_picker_key(
        &mut self,
        bytes: &[u8],
        display: &mut TuiDisplay,
        projection: &LayoutProjection,
    ) -> Option<usize> {
        let Ok((picker_entity, mut picker)) = self.space_pickers.single_mut() else {
            return None;
        };
        let ui = projection.layout_ui().unwrap_or_default();
        let spaces = &ui.spaces.spaces;
        let len = spaces.len();
        let consumed = match bytes {
            [0x1b, b'[' | b'O', b'A', ..] => {
                if len > 0 {
                    picker.selected = (picker.selected + len - 1) % len;
                }
                3
            }
            [0x1b, b'[' | b'O', b'B', ..] => {
                if len > 0 {
                    picker.selected = (picker.selected + 1) % len;
                }
                3
            }
            [0x1b] | [b'q'] => {
                self.commands.entity(picker_entity).despawn();
                display.full_clear = true;
                1
            }
            [b'k'] | [0x10] => {
                if len > 0 {
                    picker.selected = (picker.selected + len - 1) % len;
                }
                1
            }
            [b'j'] | [0x0e] => {
                if len > 0 {
                    picker.selected = (picker.selected + 1) % len;
                }
                1
            }
            [b'\r'] | [b'\n'] => {
                if let Some(space) = spaces.get(picker.selected)
                    && let Some(webview) = projection.layout_entity()
                {
                    self.commands.trigger(UiInput {
                        webview,
                        payload: SpaceAttachRequest {
                            space_id: space.id.clone(),
                        },
                    });
                }
                self.commands.entity(picker_entity).despawn();
                display.full_clear = true;
                1
            }
            _ => 1,
        };
        Some(consumed)
    }
}

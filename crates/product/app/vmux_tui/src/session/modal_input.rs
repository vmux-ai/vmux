use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_window::PrimaryWindow;
use vmux_command::CommandInvocation;
use vmux_layout::pane::{DismissDisplayPanesRequest, SelectPaneIndexRequest};
use vmux_layout::tab::RenameTabRequest;
use vmux_setting::SettingsSaveRequest;
use vmux_space::SpaceConfig;
use vmux_terminal::{DeletePasteBufferRequest, PasteBufferEntityRequest};
use vmux_transport::ServiceRequest;

use crate::input::{
    CsiInput, FindWindowStep, MouseEvent, PromptExecContext, RawKeyInput, RenameTabStep,
    TreePickerStep, TuiBufferPicker,
};
use crate::terminal::TerminalDriver;
use crate::world::{
    BootConfig, FindWindowEntry, LayoutProjection, PowerOverlayState, TreeEntry,
    WorkspaceTreeQuery, WorkspaceWindowQuery,
};

use super::input::SessionInputSet;
use super::types::{
    FindWindowModal, RenameTabModal, TreePickerModal, TuiDisplay, TuiInputQueue, TuiModals,
};

pub(super) struct TuiModalInputPlugin;

impl Plugin for TuiModalInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PreUpdate,
            (
                consume_power_modal,
                consume_buffer_picker,
                consume_modal_keys,
            )
                .chain()
                .in_set(SessionInputSet::Modal),
        );
    }
}

fn consume_power_modal(
    mut windows: Query<(&mut TuiDisplay, &mut TuiInputQueue), With<PrimaryWindow>>,
    mut drivers: Query<&mut TerminalDriver>,
    power: PowerOverlayState,
    mut rename_tabs: Query<(Entity, &mut RenameTabModal)>,
    mut tree_pickers: Query<(Entity, &mut TreePickerModal)>,
    mut find_windows: Query<(Entity, &mut FindWindowModal)>,
    mut commands: Commands,
) {
    let Ok((mut display, mut queue)) = windows.single_mut() else {
        return;
    };
    let Some((bytes, flush)) = queue.active.take() else {
        return;
    };
    let mut idx = 0usize;
    while idx < bytes.len() {
        if display.modal_closed {
            queue.chunks.push_front((bytes[idx..].to_vec(), flush));
            return;
        }
        let rest = &bytes[idx..];
        if !flush && (bool::from(CsiInput(rest)) || bool::from(RawKeyInput(rest))) {
            if let Ok(mut driver) = drivers.single_mut() {
                driver.pending_input.extend_from_slice(rest);
            }
            return;
        }
        if MouseEvent::try_from(rest).is_ok() {
            queue.chunks.push_front((rest.to_vec(), flush));
            return;
        }
        let (consumed, close_entity) = if power.active_display_panes().is_some() {
            let Some((byte, consumed)) = Option::<(u8, usize)>::from(CsiInput(rest))
                .or_else(|| Option::<usize>::from(CsiInput(rest)).map(|len| (0, len)))
                .or_else(|| rest.first().map(|byte| (*byte, 1)))
            else {
                break;
            };
            if byte.is_ascii_digit() {
                commands.write_message(SelectPaneIndexRequest {
                    index: usize::from(byte - b'0'),
                });
            } else {
                commands.write_message(DismissDisplayPanesRequest);
            }
            (consumed, None)
        } else if let Ok((entity, mut modal)) = rename_tabs.single_mut() {
            let step = RenameTabStep::from((rest, &mut modal.draft));
            if step.commit {
                let trimmed = modal.draft.trim().to_owned();
                if !trimmed.is_empty() {
                    commands.write_message(RenameTabRequest {
                        tab: Some(modal.tab.to_bits().to_string()),
                        name: Some(trimmed),
                    });
                }
            }
            (step.consumed, step.close.then_some(entity))
        } else if let Ok((entity, mut modal)) = tree_pickers.single_mut() {
            let entries = Vec::<TreeEntry>::from(WorkspaceTreeQuery(&power, &modal.collapsed));
            let step = TreePickerStep::from((rest, &mut *modal, entries.as_slice()));
            if let Some(jump) = step.jump {
                commands.write_message(jump);
            }
            (step.consumed, step.close.then_some(entity))
        } else if let Ok((entity, mut modal)) = find_windows.single_mut() {
            let entries =
                Vec::<FindWindowEntry>::from(WorkspaceWindowQuery(&power, modal.query.as_str()));
            let step = FindWindowStep::from((rest, &mut *modal, entries.as_slice()));
            if let Some(jump) = step.jump {
                commands.write_message(jump);
            }
            (step.consumed, step.close.then_some(entity))
        } else {
            break;
        };
        if let Some(entity) = close_entity {
            commands.entity(entity).try_despawn();
            display.modal_closed = true;
        }
        display.full_clear = true;
        idx += consumed;
    }
    if idx < bytes.len() {
        let remaining = if idx == 0 {
            bytes
        } else {
            bytes[idx..].to_vec()
        };
        queue.active = Some((remaining, flush));
    }
}

fn consume_buffer_picker(
    mut windows: Query<(&mut TuiDisplay, &mut TuiInputQueue), With<PrimaryWindow>>,
    mut drivers: Query<&mut TerminalDriver>,
    mut buffer_picker: TuiBufferPicker,
    mut paste_buffer_entities: MessageWriter<PasteBufferEntityRequest>,
    mut delete_buffer_entities: MessageWriter<DeletePasteBufferRequest>,
) {
    let Ok((mut display, mut queue)) = windows.single_mut() else {
        return;
    };
    let Some((bytes, flush)) = queue.active.take() else {
        return;
    };
    let mut idx = 0usize;
    while idx < bytes.len() {
        if display.modal_closed {
            queue.chunks.push_front((bytes[idx..].to_vec(), flush));
            return;
        }
        let rest = &bytes[idx..];
        if !flush && (bool::from(CsiInput(rest)) || bool::from(RawKeyInput(rest))) {
            if let Ok(mut driver) = drivers.single_mut() {
                driver.pending_input.extend_from_slice(rest);
            }
            return;
        }
        if MouseEvent::try_from(rest).is_ok() {
            queue.chunks.push_front((rest.to_vec(), flush));
            return;
        }
        let Some(consumed) = buffer_picker.handle_key(
            rest,
            &mut display,
            &mut paste_buffer_entities,
            &mut delete_buffer_entities,
        ) else {
            break;
        };
        idx += consumed;
    }
    if idx < bytes.len() {
        let remaining = if idx == 0 {
            bytes
        } else {
            bytes[idx..].to_vec()
        };
        queue.active = Some((remaining, flush));
    }
}

fn consume_modal_keys(
    mut windows: Query<(&mut TuiDisplay, &mut TuiInputQueue), With<PrimaryWindow>>,
    mut configs: Query<(
        Option<&BootConfig>,
        Option<&mut SpaceConfig>,
        Option<&mut TerminalDriver>,
    )>,
    projection: LayoutProjection,
    mut modals: TuiModals,
    mut prompt_ctx: PromptExecContext,
    mut settings_saves: MessageWriter<SettingsSaveRequest>,
    mut command_invocations: MessageWriter<CommandInvocation>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    let Ok((mut display, mut queue)) = windows.single_mut() else {
        return;
    };
    let Some((bytes, flush)) = queue.active.take() else {
        return;
    };
    let mut idx = 0usize;
    while idx < bytes.len() {
        if display.modal_closed {
            queue.chunks.push_front((bytes[idx..].to_vec(), flush));
            return;
        }
        let rest = &bytes[idx..];
        if !flush && (bool::from(CsiInput(rest)) || bool::from(RawKeyInput(rest))) {
            if let Some(mut driver) = configs.iter_mut().find_map(|(_, _, d)| d) {
                driver.pending_input.extend_from_slice(rest);
            }
            return;
        }
        if MouseEvent::try_from(rest).is_ok() {
            queue.chunks.push_front((rest.to_vec(), flush));
            return;
        }
        let Some(boot) = configs.iter().find_map(|(b, _, _)| b).cloned() else {
            break;
        };
        let Some(mut space_config) = configs.iter_mut().find_map(|(_, s, _)| s) else {
            break;
        };
        let Some(consumed) = modals.handle_modal_key(
            &mut prompt_ctx,
            rest,
            &mut display,
            &boot,
            &projection,
            &mut space_config,
            (
                &mut settings_saves,
                &mut command_invocations,
                &mut service_requests,
            ),
        ) else {
            break;
        };
        idx += consumed;
    }
    if idx < bytes.len() {
        let remaining = if idx == 0 {
            bytes
        } else {
            bytes[idx..].to_vec()
        };
        queue.active = Some((remaining, flush));
    }
}

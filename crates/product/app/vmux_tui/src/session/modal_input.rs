use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_window::PrimaryWindow;
use vmux_command::CommandInvocation;
use vmux_setting::SettingsSaveRequest;
use vmux_space::SpaceConfig;
use vmux_terminal::{DeletePasteBufferRequest, PasteBufferEntityRequest};
use vmux_transport::ServiceRequest;

use crate::input::{
    CsiInput, MouseEvent, PowerModalInput, PromptExecContext, RawKeyInput, TuiBufferPicker,
};
use crate::terminal::TerminalDriver;
use crate::world::{BootConfig, LayoutProjection};

use super::input::SessionInputSet;
use super::types::{TuiDisplay, TuiInputQueue, TuiModals};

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
    mut power_modals: PowerModalInput,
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
        if !flush
            && (CsiInput(rest).is_incomplete_escape() || RawKeyInput(rest).is_incomplete_utf8())
        {
            if let Ok(mut driver) = drivers.single_mut() {
                driver.pending_input.extend_from_slice(rest);
            }
            return;
        }
        if MouseEvent::parse(rest).is_some() {
            queue.chunks.push_front((rest.to_vec(), flush));
            return;
        }
        let Some(consumed) = power_modals.handle(rest, &mut display) else {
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
        if !flush
            && (CsiInput(rest).is_incomplete_escape() || RawKeyInput(rest).is_incomplete_utf8())
        {
            if let Ok(mut driver) = drivers.single_mut() {
                driver.pending_input.extend_from_slice(rest);
            }
            return;
        }
        if MouseEvent::parse(rest).is_some() {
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
        if !flush
            && (CsiInput(rest).is_incomplete_escape() || RawKeyInput(rest).is_incomplete_utf8())
        {
            if let Some(mut driver) = configs.iter_mut().find_map(|(_, _, d)| d) {
                driver.pending_input.extend_from_slice(rest);
            }
            return;
        }
        if MouseEvent::parse(rest).is_some() {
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

use bevy::prelude::{Commands, Entity, MessageWriter, ResMut};
use vmux_command::CommandInvocation;
use vmux_ecs::service::ServiceRequest;
use vmux_setting::{AppSettings, SettingsSaveRequest};

use crate::input::{CsiInput, RawKeyInput};
use crate::session::{CommandPromptModal, TuiDisplay, TuiModals};
use crate::world::{BootConfig, LayoutProjection};

use super::command_exec::{PromptActionExec, PromptSpaceExec};
use super::command_parse::{TuiPromptCommand, TuiPromptParser};

impl TuiModals<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn handle_command_prompt_key(
        &mut self,
        bytes: &[u8],
        display: &mut TuiDisplay,
        boot: &BootConfig,
        projection: &LayoutProjection,
        app_settings: &mut ResMut<AppSettings>,
        settings_saves: &mut MessageWriter<SettingsSaveRequest>,
        command_invocations: &mut MessageWriter<CommandInvocation>,
        service_requests: &mut MessageWriter<ServiceRequest>,
    ) -> Option<usize> {
        let Ok((entity, mut prompt)) = self.command_prompts.single_mut() else {
            return None;
        };
        let (byte, consumed) = if let Some(decoded) = CsiInput(bytes).modal_byte() {
            decoded
        } else if let Some(len) = CsiInput(bytes).csi_len() {
            return Some(len);
        } else if matches!(bytes, [0x1b, b'O', _, ..]) {
            return Some(3);
        } else if let Some(&first) = bytes.first()
            && first < 0x80
        {
            (first, 1)
        } else if let Some((event, consumed)) = RawKeyInput(bytes).parse() {
            if let Some(ch) = event.ch {
                prompt.input.push(ch);
                prompt.error = None;
            }
            return Some(consumed);
        } else {
            return Some(1);
        };
        let mut applier = PromptByteApply {
            commands: &mut self.commands,
            projection,
        };
        applier.apply(
            entity,
            &mut prompt,
            byte,
            display,
            boot,
            app_settings,
            settings_saves,
            command_invocations,
            service_requests,
        );
        Some(consumed)
    }
}

struct PromptByteApply<'a, 'w, 's, 'pw, 'ps> {
    commands: &'a mut Commands<'w, 's>,
    projection: &'a LayoutProjection<'pw, 'ps>,
}

impl PromptByteApply<'_, '_, '_, '_, '_> {
    #[allow(clippy::too_many_arguments)]
    fn apply(
        &mut self,
        entity: Entity,
        prompt: &mut CommandPromptModal,
        byte: u8,
        display: &mut TuiDisplay,
        boot: &BootConfig,
        app_settings: &mut ResMut<AppSettings>,
        settings_saves: &mut MessageWriter<SettingsSaveRequest>,
        command_invocations: &mut MessageWriter<CommandInvocation>,
        service_requests: &mut MessageWriter<ServiceRequest>,
    ) {
        match byte {
            0x1b | 0x03 => {
                self.commands.entity(entity).despawn();
                display.full_clear = true;
            }
            0x7f | 0x08 => {
                prompt.input.pop();
                prompt.error = None;
            }
            0x15 => {
                prompt.input.clear();
                prompt.error = None;
            }
            b'\r' | b'\n' => match TuiPromptParser(&prompt.input).parse() {
                Ok(None) => {
                    self.commands.entity(entity).despawn();
                    display.full_clear = true;
                }
                Ok(Some(cmd)) => {
                    let result = match cmd {
                        TuiPromptCommand::NewSpace { .. }
                        | TuiPromptCommand::RenameSpace { .. }
                        | TuiPromptCommand::DeleteSpace { .. }
                        | TuiPromptCommand::SwitchSpace { .. } => PromptSpaceExec {
                            commands: self.commands,
                            projection: self.projection,
                        }
                        .run(cmd, boot, app_settings, settings_saves),
                        other => PromptActionExec {
                            commands: self.commands,
                            projection: self.projection,
                        }
                        .run(
                            other,
                            display,
                            boot,
                            command_invocations,
                            service_requests,
                        ),
                    };
                    match result {
                        Ok(()) => {
                            self.commands.entity(entity).despawn();
                            display.full_clear = true;
                        }
                        Err(err) => prompt.error = Some(err),
                    }
                }
                Err(err) => prompt.error = Some(err),
            },
            0x20..=0x7e => {
                prompt.input.push(byte as char);
                prompt.error = None;
            }
            _ => {}
        }
    }
}

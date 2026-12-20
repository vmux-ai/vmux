use bevy::prelude::{Entity, MessageWriter, ResMut};
use vmux_command::CommandInvocation;
use vmux_ecs::service::ServiceRequest;
use vmux_setting::SettingsSaveRequest;
use vmux_space::SpaceConfig;

use crate::session::{TuiDisplay, TuiModals};
use crate::world::{BootConfig, LayoutProjection};

use super::command_parse::{TuiPromptCommand, TuiPromptParser};

impl TuiModals<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn apply_prompt_byte(
        &mut self,
        projection: &LayoutProjection,
        entity: Entity,
        byte: u8,
        display: &mut TuiDisplay,
        boot: &BootConfig,
        space_config: &mut ResMut<SpaceConfig>,
        settings_saves: &mut MessageWriter<SettingsSaveRequest>,
        command_invocations: &mut MessageWriter<CommandInvocation>,
        service_requests: &mut MessageWriter<ServiceRequest>,
    ) {
        match byte {
            0x1b | 0x03 => {
                self.commands.entity(entity).try_despawn();
                display.modal_closed = true;
                display.full_clear = true;
            }
            0x7f | 0x08 => {
                if let Ok((_, mut prompt)) = self.command_prompts.get_mut(entity) {
                    prompt.input.pop();
                    prompt.error = None;
                }
            }
            0x15 => {
                if let Ok((_, mut prompt)) = self.command_prompts.get_mut(entity) {
                    prompt.input.clear();
                    prompt.error = None;
                }
            }
            b'\r' | b'\n' => {
                let parsed = self
                    .command_prompts
                    .get(entity)
                    .ok()
                    .map(|(_, prompt)| TuiPromptParser(&prompt.input).parse());
                match parsed {
                    Some(Ok(None)) => {
                        self.commands.entity(entity).try_despawn();
                        display.modal_closed = true;
                        display.full_clear = true;
                    }
                    Some(Ok(Some(cmd))) => {
                        let result = match cmd {
                            TuiPromptCommand::NewSpace { .. }
                            | TuiPromptCommand::RenameSpace { .. }
                            | TuiPromptCommand::DeleteSpace { .. }
                            | TuiPromptCommand::SwitchSpace { .. } => {
                                self.run_space(projection, cmd, boot, space_config, settings_saves)
                            }
                            other => self.run_action(
                                projection,
                                other,
                                display,
                                boot,
                                command_invocations,
                                service_requests,
                            ),
                        };
                        match result {
                            Ok(()) => {
                                self.commands.entity(entity).try_despawn();
                                display.modal_closed = true;
                                display.full_clear = true;
                            }
                            Err(err) => {
                                if let Ok((_, mut prompt)) = self.command_prompts.get_mut(entity) {
                                    prompt.error = Some(err);
                                }
                            }
                        }
                    }
                    Some(Err(err)) => {
                        if let Ok((_, mut prompt)) = self.command_prompts.get_mut(entity) {
                            prompt.error = Some(err);
                        }
                    }
                    None => {}
                }
            }
            0x20..=0x7e => {
                if let Ok((_, mut prompt)) = self.command_prompts.get_mut(entity) {
                    prompt.input.push(byte as char);
                    prompt.error = None;
                }
            }
            _ => {}
        }
    }
}

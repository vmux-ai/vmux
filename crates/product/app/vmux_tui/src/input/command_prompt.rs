use bevy_ecs::prelude::MessageWriter;
use vmux_command::CommandInvocation;
use vmux_setting::SettingsSaveRequest;
use vmux_space::SpaceConfig;
use vmux_transport::ServiceRequest;

use crate::input::CsiInput;
use crate::session::{TuiDisplay, TuiModals};
use crate::world::{BootConfig, LayoutProjection};

use super::command_exec::PromptExecContext;
use super::command_parse::{TuiPromptCommand, TuiPromptParser};
use super::prompt_byte::{PromptBufferEdit, PromptHistoryLog, PromptKey, PromptKeyParser};

impl TuiModals<'_, '_> {
    pub(super) fn handle_command_prompt_key(
        &mut self,
        prompt_ctx: &mut PromptExecContext,
        bytes: &[u8],
        display: &mut TuiDisplay,
        boot: &BootConfig,
        projection: &LayoutProjection,
        space_config: &mut SpaceConfig,
        (settings_saves, command_invocations, service_requests): (
            &mut MessageWriter<SettingsSaveRequest>,
            &mut MessageWriter<CommandInvocation>,
            &mut MessageWriter<ServiceRequest>,
        ),
    ) -> Option<usize> {
        let Ok((entity, _)) = self.command_prompts.single_mut() else {
            return None;
        };
        let Some((key, consumed)) = Option::<(PromptKey, usize)>::from(PromptKeyParser(bytes))
        else {
            let fallback = if matches!(bytes, [0x1b, b'O', _, ..]) {
                3
            } else {
                1
            };
            return Some(Option::<usize>::from(CsiInput(bytes)).unwrap_or(fallback));
        };
        match key {
            PromptKey::Cancel => {
                self.commands.entity(entity).try_despawn();
                (display.modal_closed, display.full_clear) = (true, true);
            }
            PromptKey::Submit => {
                let raw = self
                    .command_prompts
                    .get(entity)
                    .map_or_else(|_| String::new(), |(_, prompt)| prompt.input.clone());
                () = <()>::from(PromptHistoryLog(&mut prompt_ctx.history.entries, &raw));
                let result = Option::<TuiPromptCommand>::try_from(TuiPromptParser(&raw)).and_then(
                    |parsed| match parsed {
                        None => Ok(None),
                        Some(cmd) => prompt_ctx.execute(
                            self,
                            projection,
                            cmd,
                            display,
                            boot,
                            space_config,
                            (settings_saves, command_invocations, service_requests),
                        ),
                    },
                );
                match result {
                    Ok(None) => {
                        self.commands.entity(entity).try_despawn();
                        (display.modal_closed, display.full_clear) = (true, true);
                    }
                    Ok(Some(notice)) => {
                        if let Ok((_, mut prompt)) = self.command_prompts.get_mut(entity) {
                            prompt.input.clear();
                            prompt.completions.clear();
                            (prompt.cursor, prompt.history_index) = (0, None);
                            prompt.history = prompt_ctx.history.entries.clone();
                            (prompt.error, prompt.notice) = (None, Some(notice));
                        }
                        display.full_clear = true;
                    }
                    Err(err) => {
                        if let Ok((_, mut prompt)) = self.command_prompts.get_mut(entity) {
                            prompt.history = prompt_ctx.history.entries.clone();
                            prompt.history_index = None;
                            (prompt.error, prompt.notice) = (Some(err), None);
                        }
                    }
                }
            }
            edit_key => {
                if let Ok((_, mut prompt)) = self.command_prompts.get_mut(entity) {
                    let prompt = &mut *prompt;
                    () = <()>::from(PromptBufferEdit {
                        input: &mut prompt.input,
                        cursor: &mut prompt.cursor,
                        history: &prompt.history,
                        history_index: &mut prompt.history_index,
                        completions: &mut prompt.completions,
                        draft: &mut prompt.draft,
                        error: &mut prompt.error,
                        notice: &mut prompt.notice,
                        key: edit_key,
                    });
                }
            }
        }
        Some(consumed)
    }
}

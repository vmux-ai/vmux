use bevy::prelude::{MessageWriter, ResMut};
use vmux_command::CommandInvocation;
use vmux_ecs::service::ServiceRequest;
use vmux_setting::SettingsSaveRequest;
use vmux_space::SpaceConfig;

use crate::session::{TuiDisplay, TuiModals};
use crate::world::{BootConfig, LayoutProjection};

use super::command_exec::PromptExecContext;

impl TuiModals<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn handle_modal_key(
        &mut self,
        prompt_ctx: &mut PromptExecContext,
        bytes: &[u8],
        display: &mut TuiDisplay,
        boot: &BootConfig,
        projection: &LayoutProjection,
        space_config: &mut ResMut<SpaceConfig>,
        settings_saves: &mut MessageWriter<SettingsSaveRequest>,
        command_invocations: &mut MessageWriter<CommandInvocation>,
        service_requests: &mut MessageWriter<ServiceRequest>,
    ) -> Option<usize> {
        if let Some(consumed) = self.handle_command_prompt_key(
            prompt_ctx,
            bytes,
            display,
            boot,
            projection,
            space_config,
            settings_saves,
            command_invocations,
            service_requests,
        ) {
            return Some(consumed);
        }
        if let Ok((nav_entity, mut nav)) = self.navigators.single_mut() {
            let (consumed, action) =
                crate::navigator::NavigatorKeyInput(bytes).handle_key(&mut nav);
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
        if !self.settings_modals.modals.is_empty() {
            let state = self.settings_state();
            if let Ok((modal_entity, mut modal)) = self.settings_modals.modals.single_mut() {
                let (consumed, close, mutation) =
                    crate::settings::SettingsKeyPress(bytes).apply(&mut modal, &state);
                if let Some(mutation) = mutation {
                    self.apply_settings_mutation(mutation, display, boot, projection);
                }
                if close {
                    self.commands.entity(modal_entity).try_despawn();
                    display.modal_closed = true;
                }
                display.full_clear = true;
                return Some(consumed);
            }
        }
        self.handle_space_picker_key(bytes, display, projection)
    }
}

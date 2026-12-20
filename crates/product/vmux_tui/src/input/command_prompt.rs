use bevy::prelude::{MessageWriter, ResMut};
use vmux_command::CommandInvocation;
use vmux_ecs::service::ServiceRequest;
use vmux_setting::SettingsSaveRequest;
use vmux_space::SpaceConfig;

use crate::input::{CsiInput, RawKeyInput};
use crate::session::{TuiDisplay, TuiModals};
use crate::world::{BootConfig, LayoutProjection};

impl TuiModals<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn handle_command_prompt_key(
        &mut self,
        bytes: &[u8],
        display: &mut TuiDisplay,
        boot: &BootConfig,
        projection: &LayoutProjection,
        space_config: &mut ResMut<SpaceConfig>,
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
        self.apply_prompt_byte(
            projection,
            entity,
            byte,
            display,
            boot,
            space_config,
            settings_saves,
            command_invocations,
            service_requests,
        );
        Some(consumed)
    }
}

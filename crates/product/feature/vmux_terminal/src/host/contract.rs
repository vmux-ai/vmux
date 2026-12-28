use bevy_app::prelude::*;
use vmux_contract::page::{PaneFontZoomRequest, PaneRestartRequest};

use crate::theme::TerminalFontSizeCommand;
use crate::{RunShellRequest, TerminalReinputRequest, TerminalSendRequest};

pub struct TerminalContractPlugin;

impl Plugin for TerminalContractPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<RunShellRequest>()
            .add_message::<TerminalFontSizeCommand>()
            .add_message::<PaneFontZoomRequest>()
            .add_message::<PaneRestartRequest>()
            .add_message::<TerminalReinputRequest>()
            .add_message::<TerminalSendRequest>();
    }

    fn is_unique(&self) -> bool {
        false
    }
}

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::open_target::{PaneDirection, PaneOpenMode, PaneTarget};
use vmux_feature::command::CommandMessagePlugin;
#[cfg(test)]
use vmux_feature::manifest::FeaturePlugin;

pub struct PaneCommandPlugin;

impl Plugin for PaneCommandPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(test)]
        app.add_plugins(FeaturePlugin::new(crate::Feature::MANIFEST));
        app.add_plugins(CommandMessagePlugin {
            registrations: &[
                OpenRequest::COMMAND_MESSAGE,
                CloseRequest::COMMAND_MESSAGE,
                FocusRequest::COMMAND_MESSAGE,
                ArrangeRequest::COMMAND_MESSAGE,
                ResizeRequest::COMMAND_MESSAGE,
                ToggleZoomRequest::COMMAND_MESSAGE,
            ],
        })
        .add_message::<OpenRequest>()
        .add_message::<CloseRequest>()
        .add_message::<FocusRequest>()
        .add_message::<ArrangeRequest>()
        .add_message::<ResizeRequest>()
        .add_message::<ToggleZoomRequest>();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneArrangement {
    SwapPrevious,
    SwapNext,
    RotateForward,
    RotateBackward,
    MirrorAuto,
    MirrorHorizontal,
    MirrorVertical,
}

#[vmux_feature::command::command(
    direction = {
        "open_in_pane_top" => PaneDirection::Top,
        "open_in_pane_right" => PaneDirection::Right,
        "open_in_pane_bottom" => PaneDirection::Bottom,
        "open_in_pane_left" => PaneDirection::Left,
    }
)]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct OpenRequest {
    pub direction: PaneDirection,
    #[command(default = PaneTarget::NewSplit)]
    pub target: PaneTarget,
    #[command(default = PaneOpenMode::NewStack)]
    pub mode: PaneOpenMode,
    pub url: Option<String>,
}

#[vmux_feature::command::command("close_pane")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CloseRequest;

#[vmux_feature::command::command(
    "toggle_pane" => Self { direction: None, last: false },
    "select_pane_left" => Self { direction: Some(PaneDirection::Left), last: false },
    "select_pane_right" => Self { direction: Some(PaneDirection::Right), last: false },
    "select_pane_up" => Self { direction: Some(PaneDirection::Top), last: false },
    "select_pane_down" => Self { direction: Some(PaneDirection::Bottom), last: false },
    "select_pane_last" => Self { direction: None, last: true },
)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FocusRequest {
    pub direction: Option<PaneDirection>,
    pub last: bool,
}

impl FocusRequest {
    pub fn next() -> Self {
        Self {
            direction: None,
            last: false,
        }
    }

    pub fn direction(direction: PaneDirection) -> Self {
        Self {
            direction: Some(direction),
            last: false,
        }
    }
}

#[vmux_feature::command::command(
    "swap_pane_prev" => Self(PaneArrangement::SwapPrevious),
    "swap_pane_next" => Self(PaneArrangement::SwapNext),
    "rotate_forward" => Self(PaneArrangement::RotateForward),
    "rotate_backward" => Self(PaneArrangement::RotateBackward),
    "mirror_panes" => Self(PaneArrangement::MirrorAuto),
    "mirror_panes_horizontal" => Self(PaneArrangement::MirrorHorizontal),
    "mirror_panes_vertical" => Self(PaneArrangement::MirrorVertical),
)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArrangeRequest(pub PaneArrangement);

#[vmux_feature::command::command(
    "equalize_pane_size" => Self::equalize(),
    "resize_pane_left" => Self::direction(PaneDirection::Left),
    "resize_pane_right" => Self::direction(PaneDirection::Right),
    "resize_pane_up" => Self::direction(PaneDirection::Top),
    "resize_pane_down" => Self::direction(PaneDirection::Bottom),
)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResizeRequest {
    pub direction: Option<PaneDirection>,
}

impl ResizeRequest {
    pub fn equalize() -> Self {
        Self { direction: None }
    }

    pub fn direction(direction: PaneDirection) -> Self {
        Self {
            direction: Some(direction),
        }
    }
}

#[vmux_feature::command::command("zoom_pane")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToggleZoomRequest;

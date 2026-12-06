use bevy::prelude::*;
use vmux_api::open_target::{PaneDirection, PaneOpenMode, PaneTarget};
use vmux_command::{CommandInvocation, CommandRuntimePlugin};
#[cfg(test)]
use vmux_feature::manifest::FeaturePlugin;

pub struct PaneCommandPlugin;

impl Plugin for PaneCommandPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(test)]
        app.add_plugins(FeaturePlugin::<crate::Feature>::default());
        if !app.is_plugin_added::<CommandRuntimePlugin>() {
            app.add_plugins(CommandRuntimePlugin);
        }
        app.add_message::<OpenRequest>()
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

#[vmux_command::command(message)]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct OpenRequest {
    pub direction: PaneDirection,
    pub target: PaneTarget,
    pub mode: PaneOpenMode,
    pub url: Option<String>,
}

impl TryFrom<&CommandInvocation> for OpenRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        match invocation.id.as_str() {
            "open_in_pane_top" => Ok(Self {
                direction: PaneDirection::Top,
                target: invocation
                    .argument("target")
                    .unwrap_or(PaneTarget::NewSplit),
                mode: invocation
                    .argument("mode")
                    .unwrap_or(PaneOpenMode::NewStack),
                url: invocation.argument("url"),
            }),
            "open_in_pane_right" => Ok(Self {
                direction: PaneDirection::Right,
                target: invocation
                    .argument("target")
                    .unwrap_or(PaneTarget::NewSplit),
                mode: invocation
                    .argument("mode")
                    .unwrap_or(PaneOpenMode::NewStack),
                url: invocation.argument("url"),
            }),
            "open_in_pane_bottom" => Ok(Self {
                direction: PaneDirection::Bottom,
                target: invocation
                    .argument("target")
                    .unwrap_or(PaneTarget::NewSplit),
                mode: invocation
                    .argument("mode")
                    .unwrap_or(PaneOpenMode::NewStack),
                url: invocation.argument("url"),
            }),
            "open_in_pane_left" => Ok(Self {
                direction: PaneDirection::Left,
                target: invocation
                    .argument("target")
                    .unwrap_or(PaneTarget::NewSplit),
                mode: invocation
                    .argument("mode")
                    .unwrap_or(PaneOpenMode::NewStack),
                url: invocation.argument("url"),
            }),
            _ => Err(()),
        }
    }
}

#[vmux_command::command(message)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CloseRequest;

impl TryFrom<&CommandInvocation> for CloseRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        (invocation.id == "close_pane").then_some(Self).ok_or(())
    }
}

#[vmux_command::command(message)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FocusRequest {
    pub direction: Option<PaneDirection>,
}

impl FocusRequest {
    pub fn next() -> Self {
        Self { direction: None }
    }

    pub fn direction(direction: PaneDirection) -> Self {
        Self {
            direction: Some(direction),
        }
    }
}

impl TryFrom<&CommandInvocation> for FocusRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        match invocation.id.as_str() {
            "toggle_pane" => Ok(Self::next()),
            "select_pane_left" => Ok(Self::direction(PaneDirection::Left)),
            "select_pane_right" => Ok(Self::direction(PaneDirection::Right)),
            "select_pane_up" => Ok(Self::direction(PaneDirection::Top)),
            "select_pane_down" => Ok(Self::direction(PaneDirection::Bottom)),
            _ => Err(()),
        }
    }
}

#[vmux_command::command(message)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArrangeRequest(pub PaneArrangement);

impl TryFrom<&CommandInvocation> for ArrangeRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        match invocation.id.as_str() {
            "swap_pane_prev" => Ok(Self(PaneArrangement::SwapPrevious)),
            "swap_pane_next" => Ok(Self(PaneArrangement::SwapNext)),
            "rotate_forward" => Ok(Self(PaneArrangement::RotateForward)),
            "rotate_backward" => Ok(Self(PaneArrangement::RotateBackward)),
            "mirror_panes" => Ok(Self(PaneArrangement::MirrorAuto)),
            "mirror_panes_horizontal" => Ok(Self(PaneArrangement::MirrorHorizontal)),
            "mirror_panes_vertical" => Ok(Self(PaneArrangement::MirrorVertical)),
            _ => Err(()),
        }
    }
}

#[vmux_command::command(message)]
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

impl TryFrom<&CommandInvocation> for ResizeRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        match invocation.id.as_str() {
            "equalize_pane_size" => Ok(Self::equalize()),
            "resize_pane_left" => Ok(Self::direction(PaneDirection::Left)),
            "resize_pane_right" => Ok(Self::direction(PaneDirection::Right)),
            "resize_pane_up" => Ok(Self::direction(PaneDirection::Top)),
            "resize_pane_down" => Ok(Self::direction(PaneDirection::Bottom)),
            _ => Err(()),
        }
    }
}

#[vmux_command::command(message)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToggleZoomRequest;

impl TryFrom<&CommandInvocation> for ToggleZoomRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        (invocation.id == "zoom_pane").then_some(Self).ok_or(())
    }
}

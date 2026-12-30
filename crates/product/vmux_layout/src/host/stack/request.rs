use bevy_ecs::prelude::*;
pub use vmux_contract::layout::stack::{
    CloseRequest, CloseStackReason, CloseStackRequest, FocusRequest, MoveRequest,
};
pub use vmux_contract::{OpenPolicy, OpenRequest};

use super::super::target::SiblingDirection;

#[vmux_manifest::command::command("open_in_new_stack")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub(super) struct OpenCommandRequest {
    pub url: Option<String>,
}

#[vmux_manifest::command::command("stack_close")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CloseCommandRequest;

#[vmux_manifest::command::command(
    "stack_next" => Self(SiblingDirection::Next),
    "stack_previous" => Self(SiblingDirection::Previous),
)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FocusCommandRequest(pub SiblingDirection);

#[vmux_manifest::command::command(
    "stack_swap_prev" => Self(SiblingDirection::Previous),
    "stack_swap_next" => Self(SiblingDirection::Next),
)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MoveCommandRequest(pub SiblingDirection);

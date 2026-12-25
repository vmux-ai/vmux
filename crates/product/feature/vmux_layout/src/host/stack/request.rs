use bevy::prelude::*;
pub use vmux_ecs::{OpenPolicy, OpenRequest};

use super::super::target::SiblingDirection;

#[vmux_feature::command::command("open_in_new_stack")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub(super) struct OpenCommandRequest {
    pub url: Option<String>,
}

#[vmux_feature::command::command("stack_close")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CloseRequest;

#[vmux_feature::command::command(
    "stack_next" => Self(SiblingDirection::Next),
    "stack_previous" => Self(SiblingDirection::Previous),
)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FocusRequest(pub SiblingDirection);

#[vmux_feature::command::command(
    "stack_swap_prev" => Self(SiblingDirection::Previous),
    "stack_swap_next" => Self(SiblingDirection::Next),
)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct MoveRequest(pub SiblingDirection);

#[derive(Message, Clone, Copy)]
pub struct CloseStackRequest {
    pub stack: Entity,
    pub reason: CloseStackReason,
}

impl CloseStackRequest {
    pub fn by_user(stack: Entity) -> Self {
        Self {
            stack,
            reason: CloseStackReason::ByUser,
        }
    }

    pub fn tidying(stack: Entity) -> Self {
        Self {
            stack,
            reason: CloseStackReason::Tidying,
        }
    }

    pub fn reset_pane(stack: Entity) -> Self {
        Self {
            stack,
            reason: CloseStackReason::ResetPane,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseStackReason {
    ByUser,
    Tidying,
    ResetPane,
}

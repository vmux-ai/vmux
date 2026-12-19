use bevy::prelude::*;

use super::super::target::SiblingDirection;

#[vmux_command::command("open_in_new_stack")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct OpenRequest {
    pub url: Option<String>,
    #[command(value = OpenPolicy::ReplaceStartup)]
    pub policy: OpenPolicy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenPolicy {
    NewStack,
    ReplaceStartup,
    FocusExact,
    FocusReusable,
}

#[vmux_command::command("stack_close")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CloseRequest;

#[vmux_command::command(
    "stack_next" => Self(SiblingDirection::Next),
    "stack_previous" => Self(SiblingDirection::Previous),
)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FocusRequest(pub SiblingDirection);

#[vmux_command::command(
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

use bevy::prelude::*;
use vmux_command::CommandInvocation;

use super::super::target::SiblingDirection;

#[vmux_command::command(message)]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct OpenRequest {
    pub url: Option<String>,
    pub policy: OpenPolicy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenPolicy {
    NewStack,
    ReplaceStartup,
    FocusExact,
    FocusReusable,
}

impl TryFrom<&CommandInvocation> for OpenRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        match invocation.id.as_str() {
            "open_in_new_stack" => Ok(Self {
                url: vmux_command::CommandArguments(invocation).get("url"),
                policy: OpenPolicy::ReplaceStartup,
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
        (invocation.id == "stack_close").then_some(Self).ok_or(())
    }
}

#[vmux_command::command(message)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FocusRequest(pub SiblingDirection);

impl TryFrom<&CommandInvocation> for FocusRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        match invocation.id.as_str() {
            "stack_next" => Ok(Self(SiblingDirection::Next)),
            "stack_previous" => Ok(Self(SiblingDirection::Previous)),
            _ => Err(()),
        }
    }
}

#[vmux_command::command(message)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct MoveRequest(pub SiblingDirection);

impl TryFrom<&CommandInvocation> for MoveRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        match invocation.id.as_str() {
            "stack_swap_prev" => Ok(Self(SiblingDirection::Previous)),
            "stack_swap_next" => Ok(Self(SiblingDirection::Next)),
            _ => Err(()),
        }
    }
}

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

use bevy::prelude::*;
use vmux_command::{CommandInvocation, CommandRuntimePlugin};
#[cfg(test)]
use vmux_feature::manifest::FeaturePlugin;

use super::super::target::SiblingDirection;

pub struct TabCommandPlugin;

impl Plugin for TabCommandPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(test)]
        app.add_plugins(FeaturePlugin::<crate::Feature>::default());
        if !app.is_plugin_added::<CommandRuntimePlugin>() {
            app.add_plugins(CommandRuntimePlugin);
        }
        app.add_message::<OpenRequest>()
            .add_message::<CreateRequest>()
            .add_message::<CloseRequest>()
            .add_message::<FocusRequest>()
            .add_message::<MoveRequest>();
    }
}

#[vmux_command::command(message)]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct OpenRequest {
    pub url: Option<String>,
}

impl TryFrom<&CommandInvocation> for OpenRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        match invocation.id.as_str() {
            "open_in_new_tab" => Ok(Self {
                url: vmux_command::CommandArguments(invocation).get("url"),
            }),
            _ => Err(()),
        }
    }
}

#[vmux_command::command(message)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CreateRequest;

impl TryFrom<&CommandInvocation> for CreateRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        (invocation.id == "new_task").then_some(Self).ok_or(())
    }
}

#[vmux_command::command(message)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CloseRequest;

impl TryFrom<&CommandInvocation> for CloseRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        (invocation.id == "close_tab").then_some(Self).ok_or(())
    }
}

#[vmux_command::command(message)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FocusRequest {
    pub kind: TabFocus,
    pub index: Option<usize>,
}

impl FocusRequest {
    pub fn sibling(direction: SiblingDirection) -> Self {
        Self {
            kind: match direction {
                SiblingDirection::Previous => TabFocus::Previous,
                SiblingDirection::Next => TabFocus::Next,
            },
            index: None,
        }
    }

    pub fn index(index: usize) -> Self {
        Self {
            kind: TabFocus::Index,
            index: Some(index),
        }
    }

    pub fn last() -> Self {
        Self {
            kind: TabFocus::Last,
            index: None,
        }
    }
}

impl TryFrom<&CommandInvocation> for FocusRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        match invocation.id.as_str() {
            "next_tab" => Ok(Self::sibling(SiblingDirection::Next)),
            "prev_tab" => Ok(Self::sibling(SiblingDirection::Previous)),
            "tab_select_1" => Ok(Self::index(0)),
            "tab_select_2" => Ok(Self::index(1)),
            "tab_select_3" => Ok(Self::index(2)),
            "tab_select_4" => Ok(Self::index(3)),
            "tab_select_5" => Ok(Self::index(4)),
            "tab_select_6" => Ok(Self::index(5)),
            "tab_select_7" => Ok(Self::index(6)),
            "tab_select_8" => Ok(Self::index(7)),
            "tab_select_last" => Ok(Self::last()),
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
            "swap_tab_prev" => Ok(Self(SiblingDirection::Previous)),
            "swap_tab_next" => Ok(Self(SiblingDirection::Next)),
            _ => Err(()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabFocus {
    Previous,
    Next,
    Index,
    Last,
}

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_manifest::command::CommandMessagePlugin;
#[cfg(test)]
use vmux_manifest::manifest::ManifestPlugin;

use super::super::target::SiblingDirection;

pub struct TabCommandPlugin;

impl Plugin for TabCommandPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(test)]
        app.add_plugins(ManifestPlugin::new(crate::Feature::MANIFEST));
        app.add_plugins(CommandMessagePlugin {
            registrations: &[
                OpenRequest::COMMAND_MESSAGE,
                CreateRequest::COMMAND_MESSAGE,
                CloseRequest::COMMAND_MESSAGE,
                FocusRequest::COMMAND_MESSAGE,
                MoveRequest::COMMAND_MESSAGE,
                RenameTabRequest::COMMAND_MESSAGE,
                ChooseTreeRequest::COMMAND_MESSAGE,
                FindWindowRequest::COMMAND_MESSAGE,
            ],
        })
        .add_message::<OpenRequest>()
        .add_message::<CreateRequest>()
        .add_message::<CloseRequest>()
        .add_message::<FocusRequest>()
        .add_message::<MoveRequest>()
        .add_message::<RenameTabRequest>()
        .add_message::<ChooseTreeRequest>()
        .add_message::<FindWindowRequest>();
    }
}

#[vmux_manifest::command::command("open_in_new_tab")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct OpenRequest {
    pub url: Option<String>,
}

#[vmux_manifest::command::command("new_task")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CreateRequest;

#[vmux_manifest::command::command("close_tab")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CloseRequest;

#[vmux_manifest::command::command(
    "next_tab" => Self { kind: TabFocus::Next, index: None },
    "prev_tab" => Self { kind: TabFocus::Previous, index: None },
    "tab_select_1" => Self { kind: TabFocus::Index, index: Some(0) },
    "tab_select_2" => Self { kind: TabFocus::Index, index: Some(1) },
    "tab_select_3" => Self { kind: TabFocus::Index, index: Some(2) },
    "tab_select_4" => Self { kind: TabFocus::Index, index: Some(3) },
    "tab_select_5" => Self { kind: TabFocus::Index, index: Some(4) },
    "tab_select_6" => Self { kind: TabFocus::Index, index: Some(5) },
    "tab_select_7" => Self { kind: TabFocus::Index, index: Some(6) },
    "tab_select_8" => Self { kind: TabFocus::Index, index: Some(7) },
    "tab_select_9" => Self { kind: TabFocus::Index, index: Some(8) },
    "tab_select_10" => Self { kind: TabFocus::Index, index: Some(9) },
    "tab_select_last" => Self { kind: TabFocus::Last, index: None },
    "tab_select_mru" => Self { kind: TabFocus::Mru, index: None },
)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FocusRequest {
    pub kind: TabFocus,
    pub index: Option<usize>,
}

#[cfg(test)]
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
}

#[vmux_manifest::command::command(
    "swap_tab_prev" => Self(SiblingDirection::Previous),
    "swap_tab_next" => Self(SiblingDirection::Next),
)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct MoveRequest(pub SiblingDirection);

#[vmux_manifest::command::command("rename_tab")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RenameTabRequest {
    pub tab: Option<String>,
    pub name: Option<String>,
}

#[vmux_manifest::command::command("choose_tree")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChooseTreeRequest;

#[vmux_manifest::command::command("find_window")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct FindWindowRequest {
    pub query: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabFocus {
    Previous,
    Next,
    Index,
    Last,
    Mru,
}

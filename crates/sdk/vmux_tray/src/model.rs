use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

use crate::platform::{Host, NativeTrayHandle, TrayPlatform};

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TrayId(pub String);

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TrayMenuItemId(pub String);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrayMenuItemKind {
    Action {
        id: TrayMenuItemId,
        label: String,
        enabled: bool,
    },
    Checkbox {
        id: TrayMenuItemId,
        label: String,
        checked: bool,
        enabled: bool,
    },
    Separator,
    Submenu {
        label: String,
        items: Box<[TrayMenuItemKind]>,
    },
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayIcon {
    pub id: TrayId,
    pub tooltip: String,
    pub title: Option<String>,
    pub icon_name: Option<String>,
    pub visible: bool,
    pub menu: Vec<TrayMenuItemKind>,
}

#[derive(Component, Debug)]
pub struct TrayHandleGuard {
    pub(crate) handle: Option<NativeTrayHandle>,
}

impl Drop for TrayHandleGuard {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            Host::remove_tray(handle);
        }
    }
}

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TrayBackend {
    #[default]
    Native,
    Headless,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrayRecordedAction {
    Create {
        id: TrayId,
        tooltip: String,
        title: Option<String>,
        icon_name: Option<String>,
        visible: bool,
        menu: Vec<TrayMenuItemKind>,
    },
    Update {
        id: TrayId,
        tooltip: String,
        title: Option<String>,
        icon_name: Option<String>,
        visible: bool,
        menu: Vec<TrayMenuItemKind>,
    },
    Remove {
        id: TrayId,
    },
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayRecordedActions {
    pub actions: Vec<TrayRecordedAction>,
}

#[derive(Message, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateTrayRequest {
    pub id: TrayId,
    pub tooltip: String,
    pub title: Option<String>,
    pub icon_name: Option<String>,
    pub menu: Vec<TrayMenuItemKind>,
}

#[derive(Message, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateTrayRequest {
    pub id: TrayId,
    pub tooltip: Option<String>,
    pub title: Option<Option<String>>,
    pub visible: Option<bool>,
    pub menu: Option<Vec<TrayMenuItemKind>>,
}

#[derive(Message, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoveTrayRequest {
    pub id: TrayId,
}

#[derive(Message, Event, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayIconClicked {
    pub id: TrayId,
}

#[derive(Message, Event, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayMenuItemClicked {
    pub tray_id: TrayId,
    pub item_id: TrayMenuItemId,
}

#[derive(Message, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InjectTrayIconClick {
    pub id: TrayId,
}

#[derive(Message, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InjectTrayMenuClick {
    pub tray_id: TrayId,
    pub item_id: TrayMenuItemId,
}

impl TryFrom<&CreateTrayRequest> for TrayIcon {
    type Error = &'static str;

    fn try_from(request: &CreateTrayRequest) -> Result<Self, Self::Error> {
        if request.id.0.trim().is_empty() {
            return Err("tray id must not be empty");
        }
        Ok(Self {
            id: request.id.clone(),
            tooltip: request.tooltip.clone(),
            title: request.title.clone(),
            icon_name: request.icon_name.clone(),
            visible: true,
            menu: request.menu.clone(),
        })
    }
}

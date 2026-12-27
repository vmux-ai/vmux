use bar::CommandBarInputPlugin;
use bevy::prelude::*;
use dispatch::CommandDispatchPlugin;
use header::HeaderCommandPlugin;
use side_sheet::SideSheetCommandPlugin;
use vmux_ecs::page::HostHistoryStep;
use vmux_feature::command::CommandMessagePlugin;
#[cfg(test)]
use vmux_feature::manifest::FeaturePlugin;

mod bar;
mod dispatch;
mod header;
mod side_sheet;

pub(crate) struct CommandPlugin;

impl Plugin for CommandPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(test)]
        app.add_plugins(FeaturePlugin::new(crate::Feature::MANIFEST));
        app.add_message::<HostHistoryStep>()
            .add_message::<NavigationRequest>()
            .add_message::<OpenRequest>()
            .add_message::<ZoomRequest>()
            .add_message::<ShowDevToolsRequest>()
            .add_plugins((
                CommandBarInputPlugin,
                CommandDispatchPlugin,
                HeaderCommandPlugin,
                SideSheetCommandPlugin,
                CommandMessagePlugin {
                    registrations: &[
                        NavigationRequest::COMMAND_MESSAGE,
                        OpenRequest::COMMAND_MESSAGE,
                        ZoomRequest::COMMAND_MESSAGE,
                        ShowDevToolsRequest::COMMAND_MESSAGE,
                    ],
                },
            ));
    }
}

#[vmux_feature::command::command(
    operation = {
        "browser_prev_page" => NavigationOperation::Back,
        "browser_next_page" => NavigationOperation::Forward,
        "browser_reload" => NavigationOperation::Reload,
        "browser_hard_reload" => NavigationOperation::HardReload,
        "browser_stop" => NavigationOperation::Stop,
    }
)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct NavigationRequest {
    #[command(value = NavigationTargetKind::Origin)]
    target_kind: NavigationTargetKind,
    #[command(caller)]
    target: Entity,
    operation: NavigationOperation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NavigationTargetKind {
    Origin,
    Surface,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavigationOperation {
    Back,
    Forward,
    Reload,
    HardReload,
    Stop,
}

impl NavigationRequest {
    pub fn focused(operation: NavigationOperation) -> Self {
        Self {
            target_kind: NavigationTargetKind::Origin,
            target: Entity::PLACEHOLDER,
            operation,
        }
    }

    pub fn surface(webview: Entity, operation: NavigationOperation) -> Self {
        Self {
            target_kind: NavigationTargetKind::Surface,
            target: webview,
            operation,
        }
    }
}

#[vmux_feature::command::command("open_in_place")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct OpenRequest {
    #[command(caller)]
    origin: Entity,
    pub url: Option<String>,
}

impl OpenRequest {
    pub fn focused(url: Option<String>) -> Self {
        Self {
            origin: Entity::PLACEHOLDER,
            url,
        }
    }
}

#[vmux_feature::command::command(
    change = {
        "browser_zoom_in" => ZoomChange::In,
        "browser_zoom_out" => ZoomChange::Out,
        "browser_zoom_reset" => ZoomChange::Reset,
    }
)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZoomRequest {
    #[command(caller)]
    origin: Entity,
    change: ZoomChange,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoomChange {
    In,
    Out,
    Reset,
}

impl ZoomRequest {
    pub fn focused(change: ZoomChange) -> Self {
        Self {
            origin: Entity::PLACEHOLDER,
            change,
        }
    }
}

#[vmux_feature::command::command("browser_dev_tools")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShowDevToolsRequest {
    #[command(caller)]
    origin: Entity,
}

impl ShowDevToolsRequest {
    pub fn focused() -> Self {
        Self {
            origin: Entity::PLACEHOLDER,
        }
    }
}

#[derive(EntityEvent)]
pub(crate) struct StopLoadingRequested {
    #[event_target]
    pub webview: Entity,
}

#[cfg(test)]
mod tests;

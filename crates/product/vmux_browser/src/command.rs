use bar::CommandBarInputPlugin;
use bevy::prelude::*;
use dispatch::CommandDispatchPlugin;
use header::HeaderCommandPlugin;
use side_sheet::SideSheetCommandPlugin;
use vmux_command::CommandInvocation;
use vmux_ecs::page::HostHistoryStep;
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
        app.add_plugins(FeaturePlugin::<crate::Feature>::default());
        if !app.is_plugin_added::<vmux_command::CommandRuntimePlugin>() {
            app.add_plugins(vmux_command::CommandRuntimePlugin);
        }
        if !app.is_plugin_added::<vmux_ecs::PrimitivesPlugin>() {
            app.add_plugins(vmux_ecs::PrimitivesPlugin);
        }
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
            ));
    }
}

#[vmux_command::command(message)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct NavigationRequest {
    target_kind: NavigationTargetKind,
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

impl TryFrom<&CommandInvocation> for NavigationRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        let operation = match invocation.id.as_str() {
            "browser_prev_page" => NavigationOperation::Back,
            "browser_next_page" => NavigationOperation::Forward,
            "browser_reload" => NavigationOperation::Reload,
            "browser_hard_reload" => NavigationOperation::HardReload,
            "browser_stop" => NavigationOperation::Stop,
            _ => return Err(()),
        };
        Ok(Self {
            target_kind: NavigationTargetKind::Origin,
            target: invocation.caller,
            operation,
        })
    }
}

#[vmux_command::command(message)]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct OpenRequest {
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

pub(crate) struct OpenRequestOps<'a>(pub(crate) &'a OpenRequest);

impl OpenRequestOps<'_> {
    pub(crate) fn resolved_url(&self, startup_url: Option<&str>) -> String {
        for candidate in [self.0.url.as_deref(), startup_url] {
            if let Some(url) = candidate.filter(|url| !url.is_empty()) {
                return url.to_string();
            }
        }
        String::new()
    }
}

impl TryFrom<&CommandInvocation> for OpenRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        (invocation.id == "open_in_place")
            .then(|| Self {
                origin: invocation.caller,
                url: vmux_command::CommandArguments(invocation).get("url"),
            })
            .ok_or(())
    }
}

#[vmux_command::command(message)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZoomRequest {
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

impl TryFrom<&CommandInvocation> for ZoomRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        let change = match invocation.id.as_str() {
            "browser_zoom_in" => ZoomChange::In,
            "browser_zoom_out" => ZoomChange::Out,
            "browser_zoom_reset" => ZoomChange::Reset,
            _ => return Err(()),
        };
        Ok(Self {
            origin: invocation.caller,
            change,
        })
    }
}

#[vmux_command::command(message)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShowDevToolsRequest {
    origin: Entity,
}

impl ShowDevToolsRequest {
    pub fn focused() -> Self {
        Self {
            origin: Entity::PLACEHOLDER,
        }
    }
}

impl TryFrom<&CommandInvocation> for ShowDevToolsRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        (invocation.id == "browser_dev_tools")
            .then_some(Self {
                origin: invocation.caller,
            })
            .ok_or(())
    }
}

#[derive(EntityEvent)]
pub(crate) struct StopLoadingRequested {
    #[event_target]
    pub webview: Entity,
}

#[cfg(test)]
mod tests;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::Commands;
use vmux_api::command_bar::SwitchTabRequest;
use vmux_contract::launcher::{HostsLauncher, StackInPaneChosen};
use vmux_ecs::CommandSet;
use vmux_manifest::command::CommandBarDismiss;

use header::HeaderCommandPlugin;
use side_sheet::SideSheetCommandPlugin;

use crate::event::{
    HeaderAddressFocusRequest, HeaderBackRequest, HeaderForwardRequest,
    HeaderPrivacyMaskToggleRequest, HeaderReloadRequest, HeaderStopRequest, RemoteCopyEvent,
    RemotePairingDismissRequest, RemotePairingShowRequest, RemoteRequest, RemoteRevokeRequest,
    SideSheetProjectOpenRequest, SideSheetProjectPageOpenRequest, SideSheetResizeEvent,
    SideSheetSectionRequest, SideSheetStackActivateRequest, SideSheetStackCloseRequest,
    SideSheetStackCreateRequest,
};
use crate::{
    pane::LeafPane,
    stack::{CloseStackReason, CloseStackRequest, Stack},
};

mod header;
mod side_sheet;
#[cfg(test)]
mod tests;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum LayoutRequestSet {
    Dispatch,
    Prepare,
    Handle,
}

pub(super) struct LayoutRequestPlugin;

impl Plugin for LayoutRequestPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                LayoutRequestSet::Dispatch,
                LayoutRequestSet::Prepare,
                LayoutRequestSet::Handle,
            )
                .chain()
                .in_set(CommandSet::ReadRequests),
        )
        .add_plugins((
            HeaderCommandPlugin,
            SideSheetCommandPlugin,
            vmux_ecs::UiIpcEventPlugin::<(SwitchTabRequest,)>::default(),
            vmux_ecs::UiIpcEventPlugin::<(
                HeaderBackRequest,
                HeaderForwardRequest,
                HeaderReloadRequest,
                HeaderStopRequest,
                HeaderAddressFocusRequest,
                HeaderPrivacyMaskToggleRequest,
                SideSheetStackActivateRequest,
                SideSheetStackCloseRequest,
                SideSheetStackCreateRequest,
                SideSheetProjectOpenRequest,
                SideSheetProjectPageOpenRequest,
            )>::default(),
            vmux_ecs::UiIpcEventPlugin::<(
                SideSheetSectionRequest,
                SideSheetResizeEvent,
                RemoteRequest,
                RemotePairingShowRequest,
                RemotePairingDismissRequest,
                RemoteCopyEvent,
                RemoteRevokeRequest,
            )>::default(),
        ))
        .add_observer(switch_tab);
    }
}

fn switch_tab(
    trigger: On<vmux_ecs::UiEvent<SwitchTabRequest>>,
    launcher_hosts: Query<&ChildOf, With<HostsLauncher>>,
    leaf_panes: Query<(Entity, &Children), LeafPane>,
    stacks: Query<(), (With<Stack>, Without<crate::presentation::Retiring>)>,
    scope: crate::window::WindowScope,
    mut chosen: MessageWriter<StackInPaneChosen>,
    mut close: MessageWriter<CloseStackRequest>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let request = &trigger.event().payload;
    let target = leaf_panes
        .iter()
        .find(|(pane, _)| {
            pane.to_bits() == request.pane && scope.contains_current_space(webview, *pane)
        })
        .and_then(|(_, children)| {
            children
                .iter()
                .filter(|stack| stacks.contains(*stack))
                .nth(request.index)
        });
    let source = launcher_hosts
        .get(webview)
        .ok()
        .map(Relationship::get)
        .filter(|stack| stacks.contains(*stack));
    if let Some(target) = target {
        chosen.write(StackInPaneChosen { stack: target });
        if let Some(source) = source
            && source != target
        {
            close.write(CloseStackRequest {
                stack: source,
                reason: CloseStackReason::Tidying,
            });
        }
    }
    commands.trigger(CommandBarDismiss {
        webview,
        restore_keyboard: true,
    });
}

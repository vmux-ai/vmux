use bevy::ecs::system::Commands;
use bevy::{ecs::relationship::Relationship, prelude::*};
use vmux_api::command_bar::SwitchTabRequest;
use vmux_command::CommandBarDismiss;
use vmux_ecs::CommandSet;
use vmux_ecs::launcher::{HostsLauncher, StackInPaneChosen};

use crate::{
    pane::{Pane, PaneSplit},
    stack::{CloseStackRequest, Stack},
};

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
        .add_plugins(vmux_ecs::UiIpcEventPlugin::<(SwitchTabRequest,)>::default())
        .add_observer(switch_tab);
    }
}

fn switch_tab(
    trigger: On<vmux_ecs::UiEvent<SwitchTabRequest>>,
    launcher_hosts: Query<&ChildOf, With<HostsLauncher>>,
    leaf_panes: Query<(Entity, &Children), (With<Pane>, Without<PaneSplit>)>,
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
            close.write(CloseStackRequest::tidying(source));
        }
    }
    commands.trigger(CommandBarDismiss::new(webview, true));
}

#[cfg(test)]
mod tests {
    use bevy::ecs::message::Messages;

    use super::*;
    use crate::pane::PaneBundle;

    #[test]
    fn selecting_existing_stack_tidies_launcher_stack() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, LayoutRequestPlugin))
            .add_message::<StackInPaneChosen>()
            .add_message::<CloseStackRequest>();
        let pane = app.world_mut().spawn(PaneBundle::default()).id();
        let launcher = app.world_mut().spawn((Stack::bundle(), ChildOf(pane))).id();
        app.world_mut().spawn((Stack::bundle(), ChildOf(pane)));
        let webview = app
            .world_mut()
            .spawn((HostsLauncher, ChildOf(launcher)))
            .id();

        app.world_mut()
            .trigger(vmux_ecs::UiEvent::<SwitchTabRequest> {
                page: webview,
                payload: SwitchTabRequest {
                    pane: pane.to_bits(),
                    index: 1,
                },
            });

        let requests = app
            .world_mut()
            .resource_mut::<Messages<CloseStackRequest>>()
            .drain()
            .collect::<Vec<_>>();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].stack, launcher);
        assert_eq!(requests[0].reason, crate::stack::CloseStackReason::Tidying);
    }
}

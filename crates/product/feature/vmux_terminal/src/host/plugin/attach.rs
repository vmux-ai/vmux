use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{EntityTarget, PageMetadata, ProcessPresentationRequest};
use vmux_history::LastActivatedAt;
use vmux_layout::placement::{
    PlaceStackRequest, PlacementCommitSet, PlacementPlugin, PlacementStarting, StackPlaced,
};
use vmux_layout::stack::Stack;
use vmux_session::Session;

use super::TerminalPlugin;
use super::bundles::ReattachedTerminalBundle;
use crate::RetainOnProcessExit;

pub(super) struct PresentationPlugin;

impl Plugin for PresentationPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<PlacementPlugin>() {
            app.add_plugins(PlacementPlugin);
        }
        app.add_message::<PendingProcessPresentation>()
            .add_observer(queue_presentation)
            .add_observer(presentation_placed)
            .add_observer(validate_presentation)
            .add_systems(PostUpdate, present.before(PlacementCommitSet));
    }
}

#[derive(Message, Clone, Copy)]
struct PendingProcessPresentation(ProcessPresentationRequest);

fn queue_presentation(
    trigger: On<ProcessPresentationRequest>,
    mut pending: MessageWriter<PendingProcessPresentation>,
) {
    pending.write(PendingProcessPresentation(*trigger.event()));
}

#[derive(Component)]
struct PendingPresentationPlacement {
    request: ProcessPresentationRequest,
    source_stack: Entity,
    source_pane: Entity,
    stack: Entity,
}

fn present(
    mut requests: MessageReader<PendingProcessPresentation>,
    stacks: Query<(Entity, &EntityTarget<Session>)>,
    parents: Query<&ChildOf>,
    mut commands: Commands,
) {
    for pending in requests.read() {
        let request = pending.0;
        let Some(source_stack) = stacks
            .iter()
            .find(|(_, target)| vmux_ecs::EntityTargetOps(**target).entity() == request.owner)
            .map(|(stack, _)| stack)
        else {
            continue;
        };
        let Ok(parent) = parents.get(source_stack) else {
            continue;
        };
        let source_pane = parent.parent();
        let stack = commands
            .spawn((Stack::bundle(), LastActivatedAt(0)))
            .insert(PageMetadata {
                url: TerminalPlugin::url().into(),
                ..Default::default()
            })
            .id();
        let operation = commands
            .spawn((
                Name::new("Place process presentation"),
                vmux_ecs::Operation::bundle("terminal.presentation.placement")
                    .expect("fixed presentation placement operation"),
                vmux_ecs::OperationRetained,
                PendingPresentationPlacement {
                    request,
                    source_stack,
                    source_pane,
                    stack,
                },
            ))
            .id();
        commands.trigger(PlaceStackRequest {
            operation,
            stack,
            anchor: source_pane,
            url: TerminalPlugin::url().into(),
            direction: None,
            automatic: true,
            primary_anchor: false,
            focus: false,
        });
    }
}

fn presentation_placed(
    event: On<StackPlaced>,
    pending: Query<&PendingPresentationPlacement>,
    sources: Query<&EntityTarget<Session>, With<Stack>>,
    sessions: Query<(), With<Session>>,
    panes: Query<(), With<vmux_layout::Pane>>,
    children: Query<&Children>,
    parents: Query<&ChildOf>,
    mut commands: Commands,
) {
    let Ok(pending) = pending.get(event.operation) else {
        return;
    };
    let source_valid = panes.contains(pending.source_pane)
        && sessions.contains(pending.request.owner)
        && sources.get(pending.source_stack).is_ok_and(|target| {
            vmux_ecs::EntityTargetOps(*target).entity() == pending.request.owner
        });
    if event.stack != pending.stack || event.result.is_err() || !source_valid {
        if !parents.contains(pending.stack)
            && children
                .get(pending.stack)
                .map_or(true, |children| children.is_empty())
        {
            commands.entity(pending.stack).try_despawn();
        }
        commands.entity(event.operation).try_despawn();
        return;
    }
    commands.spawn((
        ReattachedTerminalBundle::new(pending.request.process_id),
        RetainOnProcessExit,
        ChildOf(pending.stack),
    ));
    commands.entity(event.operation).try_despawn();
}

fn validate_presentation(
    event: On<PlacementStarting>,
    pending: Query<&PendingPresentationPlacement>,
    sources: Query<&EntityTarget<Session>, With<Stack>>,
    sessions: Query<(), With<Session>>,
    mut commands: Commands,
) {
    let Ok(pending) = pending.get(event.operation) else {
        return;
    };
    if !sessions.contains(pending.request.owner)
        || !sources.get(pending.source_stack).is_ok_and(|target| {
            vmux_ecs::EntityTargetOps(*target).entity() == pending.request.owner
        })
    {
        commands
            .entity(event.operation)
            .insert(vmux_ecs::OperationState::Canceled);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_api::protocol::ProcessId;
    use vmux_layout::tab::Tab;

    use super::super::tests::process_id;
    use crate::Terminal;

    #[test]
    fn process_presentation_does_not_take_focus_from_owner() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            PresentationPlugin,
        ));
        let tab = app.world_mut().spawn(Tab::bundle()).id();
        let pane = app
            .world_mut()
            .spawn((vmux_layout::pane::Pane::bundle(), ChildOf(tab)))
            .id();
        let session = app.world_mut().spawn(Session).id();
        let owner = app
            .world_mut()
            .spawn((
                Stack::bundle(),
                LastActivatedAt(10),
                ChildOf(pane),
                EntityTarget::<Session>::new(session),
            ))
            .id();

        app.world_mut().trigger(ProcessPresentationRequest {
            owner: session,
            process_id: ProcessId::new(),
        });
        app.update();

        let stack_times = {
            let world = app.world_mut();
            let mut query = world.query_filtered::<(Entity, &LastActivatedAt), With<Stack>>();
            query
                .iter(world)
                .map(|(entity, activated)| (entity, activated.0))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            stack_times
                .iter()
                .find(|(entity, _)| *entity == owner)
                .map(|(_, activated)| *activated),
            Some(10)
        );
        assert_eq!(
            stack_times
                .iter()
                .find(|(entity, _)| *entity != owner)
                .map(|(_, activated)| *activated),
            Some(0)
        );
    }

    #[test]
    fn process_presentation_batches_splits_for_one_session() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            PresentationPlugin,
        ));
        app.world_mut().spawn(TerminalPlugin::manifest());
        let tab = app.world_mut().spawn(Tab::bundle()).id();
        let pane = app
            .world_mut()
            .spawn((vmux_layout::pane::Pane::bundle(), ChildOf(tab)))
            .id();
        let session = app.world_mut().spawn(Session).id();
        let owner = app
            .world_mut()
            .spawn((
                Stack::bundle(),
                LastActivatedAt(10),
                ChildOf(pane),
                EntityTarget::<Session>::new(session),
            ))
            .id();
        app.world_mut().entity_mut(owner).insert(PageMetadata {
            url: "https://github.com/vmux-ai/vmux".into(),
            ..Default::default()
        });

        app.world_mut().trigger(ProcessPresentationRequest {
            owner: session,
            process_id: process_id(1),
        });
        app.world_mut().trigger(ProcessPresentationRequest {
            owner: session,
            process_id: process_id(2),
        });
        app.update();

        assert!(
            app.world()
                .get::<vmux_layout::pane::PaneSplit>(pane)
                .is_some()
        );
        let children = app.world().get::<Children>(pane).unwrap();
        assert_eq!(children.len(), 2);
        assert!(
            children
                .iter()
                .all(|child| app.world().get::<vmux_layout::pane::Pane>(child).is_some())
        );
        let world = app.world_mut();
        let mut terminals = world.query_filtered::<(&ProcessId, &ChildOf), With<Terminal>>();
        let attachments = terminals
            .iter(world)
            .map(|(process, parent)| (*process, parent.parent()))
            .collect::<Vec<_>>();
        assert_eq!(attachments.len(), 2);
        assert!(
            attachments
                .iter()
                .any(|(process, _)| *process == process_id(1))
        );
        assert!(
            attachments
                .iter()
                .any(|(process, _)| *process == process_id(2))
        );
        assert_eq!(
            world.get::<ChildOf>(attachments[0].1).unwrap().parent(),
            world.get::<ChildOf>(attachments[1].1).unwrap().parent()
        );
    }

    #[test]
    fn process_presentation_refuses_a_retired_session_without_splitting() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            PresentationPlugin,
        ));
        app.world_mut().spawn(TerminalPlugin::manifest());
        let tab = app.world_mut().spawn(Tab::bundle()).id();
        let pane = app
            .world_mut()
            .spawn((vmux_layout::pane::Pane::bundle(), ChildOf(tab)))
            .id();
        let session = app.world_mut().spawn(Session).id();
        app.world_mut().spawn((
            Stack::bundle(),
            ChildOf(pane),
            EntityTarget::<Session>::new(session),
        ));
        app.add_observer(move |_: On<PlaceStackRequest>, mut commands: Commands| {
            commands.entity(session).try_despawn();
        });
        app.world_mut().trigger(ProcessPresentationRequest {
            owner: session,
            process_id: ProcessId::new(),
        });
        app.update();
        assert!(
            app.world()
                .get::<vmux_layout::pane::PaneSplit>(pane)
                .is_none()
        );
        let world = app.world_mut();
        assert_eq!(
            world
                .query_filtered::<Entity, With<Terminal>>()
                .iter(world)
                .count(),
            0
        );
        assert_eq!(
            world
                .query_filtered::<Entity, With<Stack>>()
                .iter(world)
                .count(),
            1
        );
        assert_eq!(
            world
                .query_filtered::<Entity, With<PendingPresentationPlacement>>()
                .iter(world)
                .count(),
            0
        );
    }
}

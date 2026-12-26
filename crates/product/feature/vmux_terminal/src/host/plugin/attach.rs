use bevy::prelude::*;
use vmux_contract::session::Session;
use vmux_ecs::layout::pane::{Pane, PlaceStackRequest, PlacementStarting, StackPlaced};
use vmux_ecs::layout::stack::Stack;
use vmux_ecs::{
    EntityTarget, LastActivatedAt, LayoutSet, PageMetadata, ProcessPresentationRequest,
};

use super::TerminalPlugin;
use super::bundles::ReattachedTerminalBundle;
use crate::RetainOnProcessExit;

pub(super) struct PresentationPlugin;

impl Plugin for PresentationPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PendingProcessPresentation>()
            .add_observer(queue_presentation)
            .add_observer(presentation_placed)
            .add_observer(validate_presentation)
            .add_systems(PostUpdate, present.before(LayoutSet::PlacementCommit));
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
    mut requests: PopulatedMessageReader<PendingProcessPresentation>,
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
                vmux_ecs::OperationBundle::try_new("terminal.presentation.placement")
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
    panes: Query<(), With<Pane>>,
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
pub(crate) mod test_placement {
    use bevy::prelude::*;
    use vmux_api::open_target::PaneDirection;
    use vmux_ecs::OperationState;
    use vmux_ecs::layout::pane::{
        PaneBundle, PaneSplit, PaneSplitDirection, PlaceStackRequest, PlacementCommitSet,
        PlacementStarting, SpawnCounter, SpawnSeq, StackPlaced,
    };
    use vmux_ecs::layout::stack::Stack;

    pub(crate) struct TestPlacementPlugin;

    impl Plugin for TestPlacementPlugin {
        fn build(&self, app: &mut App) {
            app.add_observer(admit)
                .add_systems(Startup, ensure_counter)
                .configure_sets(
                    Update,
                    PlacementCommitSet.in_set(vmux_ecs::LayoutSet::PlacementCommit),
                )
                .configure_sets(
                    PostUpdate,
                    PlacementCommitSet.in_set(vmux_ecs::LayoutSet::PlacementCommit),
                )
                .add_systems(Update, (start, commit).chain().in_set(PlacementCommitSet))
                .add_systems(
                    PostUpdate,
                    (start, commit).chain().in_set(PlacementCommitSet),
                );
        }
    }

    fn ensure_counter(counters: Query<(), With<SpawnCounter>>, mut commands: Commands) {
        if counters.is_empty() {
            commands.spawn((Name::new("Pane spawn counter"), SpawnCounter::default()));
        }
    }

    #[derive(Component, Clone)]
    struct PendingPlacement {
        stack: Entity,
        anchor: Entity,
        direction: Option<PaneDirection>,
        focus: bool,
    }

    fn admit(request: On<PlaceStackRequest>, mut commands: Commands) {
        let request = request.event();
        commands.entity(request.operation).insert(PendingPlacement {
            stack: request.stack,
            anchor: request.anchor,
            direction: request.direction,
            focus: request.focus,
        });
    }

    fn start(pending: Query<Entity, With<PendingPlacement>>, mut commands: Commands) {
        for operation in &pending {
            commands.trigger(PlacementStarting { operation });
        }
    }

    fn commit(
        pending: Query<(Entity, &PendingPlacement, Option<&OperationState>)>,
        splits: Query<&Children, With<PaneSplit>>,
        stacks: Query<(Entity, &ChildOf), With<Stack>>,
        seqs: Query<&SpawnSeq>,
        mut counters: Query<&mut SpawnCounter>,
        mut commands: Commands,
    ) {
        let mut split_target = std::collections::HashMap::<Entity, Entity>::new();
        let mut next_seq = seqs.iter().map(|s| s.0).max().unwrap_or(0);
        for (operation, intent, state) in &pending {
            commands.entity(operation).remove::<PendingPlacement>();
            if matches!(
                state,
                Some(OperationState::Canceled | OperationState::Failed)
            ) {
                commands.trigger(StackPlaced {
                    operation,
                    stack: intent.stack,
                    result: Err("canceled".into()),
                });
                continue;
            }
            let target_pane = if let Some(&existing) = split_target.get(&intent.anchor) {
                existing
            } else if let Ok(children) = splits.get(intent.anchor) {
                children.last().copied().unwrap_or(intent.anchor)
            } else {
                let direction = intent
                    .direction
                    .map(PaneSplitDirection::from)
                    .unwrap_or(PaneSplitDirection::Row);
                commands
                    .entity(intent.anchor)
                    .insert(PaneSplit { direction });
                let existing_pane = commands
                    .spawn((PaneBundle::default(), ChildOf(intent.anchor)))
                    .id();
                for (stack, parent) in &stacks {
                    if parent.parent() == intent.anchor {
                        commands.entity(stack).insert(ChildOf(existing_pane));
                    }
                }
                next_seq += 1;
                if let Ok(mut counter) = counters.single_mut() {
                    counter.0 = counter.0.max(next_seq);
                    next_seq = counter.0;
                }
                let new_pane = commands
                    .spawn((
                        PaneBundle::default(),
                        SpawnSeq(next_seq),
                        ChildOf(intent.anchor),
                    ))
                    .id();
                split_target.insert(intent.anchor, new_pane);
                new_pane
            };
            let activation = if intent.focus {
                vmux_ecs::LastActivatedAt::now()
            } else {
                vmux_ecs::LastActivatedAt(0)
            };
            commands
                .entity(intent.stack)
                .insert((ChildOf(target_pane), activation));
            commands.trigger(StackPlaced {
                operation,
                stack: intent.stack,
                result: Ok(target_pane),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_placement::TestPlacementPlugin;
    use super::*;
    use vmux_api::protocol::ProcessId;
    use vmux_ecs::layout::pane::{PaneBundle, PaneSplit};
    use vmux_ecs::layout::tab::Tab;

    use super::super::tests::process_id;
    use crate::Terminal;

    #[test]
    fn process_presentation_does_not_take_focus_from_owner() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, TestPlacementPlugin, PresentationPlugin));
        let tab = app.world_mut().spawn(Tab::bundle()).id();
        let pane = app
            .world_mut()
            .spawn((PaneBundle::default(), ChildOf(tab)))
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
        app.add_plugins((MinimalPlugins, TestPlacementPlugin, PresentationPlugin));
        app.world_mut().spawn(TerminalPlugin::manifest());
        let tab = app.world_mut().spawn(Tab::bundle()).id();
        let pane = app
            .world_mut()
            .spawn((PaneBundle::default(), ChildOf(tab)))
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
            ..default()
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

        assert!(app.world().get::<PaneSplit>(pane).is_some());
        let children = app.world().get::<Children>(pane).unwrap();
        assert_eq!(children.len(), 2);
        assert!(
            children
                .iter()
                .all(|child| app.world().get::<Pane>(child).is_some())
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
        app.add_plugins((MinimalPlugins, TestPlacementPlugin, PresentationPlugin));
        app.world_mut().spawn(TerminalPlugin::manifest());
        let tab = app.world_mut().spawn(Tab::bundle()).id();
        let pane = app
            .world_mut()
            .spawn((PaneBundle::default(), ChildOf(tab)))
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
        assert!(app.world().get::<PaneSplit>(pane).is_none());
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

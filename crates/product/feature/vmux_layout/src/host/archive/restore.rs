use std::marker::PhantomData;
use vmux_cef::prelude::HostWindow;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_window::Window;
use vmux_ecs::EntityTarget;

use super::topology::{Id, InvalidTopology, Leaf, Root, Slot, Split, Weight};

mod allocation;
mod commit;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct RestoreAdmissionSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct PreflightSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct AllocateSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct TransferSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct ConsumeSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct CleanupSet;

#[derive(Component, Clone, Copy)]
pub(super) struct RestoreIntent {
    pub(super) root: Entity,
    pub(super) space: Entity,
    pub(super) window: Entity,
    pub(super) origin_matches: bool,
    pub(super) window_bound: bool,
}

#[derive(Component)]
pub(super) struct Claimed(pub(super) Entity);

#[derive(Component)]
pub(super) struct RestoreBinding {
    pub(super) operation: Entity,
    pub(super) live: Entity,
}

#[derive(Component)]
pub(super) struct ScaffoldOwner(pub(super) Entity);

#[derive(Component)]
struct Pending;

#[derive(Component)]
struct Prepared;

#[derive(Component)]
struct Allocated;

#[derive(Component)]
struct Transferred;

#[derive(Component)]
struct Promotion {
    operation: Entity,
    live: Entity,
}

#[derive(EntityEvent)]
pub(super) struct RestoreRequest {
    #[event_target]
    pub(super) operation: Entity,
    pub(super) root: Entity,
    pub(super) space: Entity,
    pub(super) window: Entity,
    pub(super) origin_matches: bool,
    pub(super) window_bound: bool,
}

pub(super) struct RestorePlugin;

impl Plugin for RestorePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                PreflightSet,
                AllocateSet,
                TransferSet,
                ConsumeSet,
                CleanupSet,
            )
                .chain()
                .after(RestoreAdmissionSet)
                .in_set(super::LayoutRequestSet::Handle),
        )
        .add_observer(admit)
        .add_systems(Update, preflight.in_set(PreflightSet))
        .add_plugins((allocation::AllocationPlugin, commit::CommitPlugin));
    }
}

fn admit(
    request: On<RestoreRequest>,
    roots: Query<Option<&Claimed>, With<Root>>,
    mut commands: Commands,
) {
    if roots
        .get(request.root)
        .map_or(true, |claimed| claimed.is_some())
    {
        commands
            .entity(request.operation)
            .remove::<vmux_ecs::OperationRetained>()
            .insert((
                vmux_ecs::OperationState::Failed,
                vmux_ecs::OperationError::new("archive is unavailable or already claimed").unwrap(),
            ));
        return;
    }
    commands.entity(request.operation).insert((
        RestoreIntent {
            root: request.root,
            space: request.space,
            window: request.window,
            origin_matches: request.origin_matches,
            window_bound: request.window_bound,
        },
        EntityTarget::<Root>::new(request.root),
        Pending,
    ));
    commands
        .entity(request.root)
        .insert(Claimed(request.operation));
}

fn preflight(world: &mut World, pending: &mut QueryState<Entity, With<Pending>>) {
    let pending = pending.iter(world).collect::<Vec<_>>();
    for operation in pending {
        let Some(intent) = world.get::<RestoreIntent>(operation).copied() else {
            continue;
        };
        let active = world
            .get::<vmux_ecs::OperationState>(operation)
            .is_some_and(|state| {
                matches!(
                    state,
                    vmux_ecs::OperationState::Pending | vmux_ecs::OperationState::Running
                )
            });
        let error = if active {
            ValidateRestore { intent, operation }
                .apply(world)
                .and_then(|()| ValidateTopology(intent.root).apply(world))
                .err()
        } else {
            Some("archive restore was canceled".into())
        };
        if let Some(error) = error {
            let op_error = vmux_ecs::OperationError::new(error).unwrap_or_else(|_| {
                vmux_ecs::OperationError::new("archive restore failed").unwrap()
            });
            world
                .entity_mut(operation)
                .remove::<Pending>()
                .insert((vmux_ecs::OperationState::Failed, op_error));
            if world
                .get::<Claimed>(intent.root)
                .is_some_and(|claim| claim.0 == operation)
            {
                world.entity_mut(intent.root).remove::<Claimed>();
            }
            continue;
        }
        world
            .entity_mut(operation)
            .remove::<Pending>()
            .insert(Prepared);
    }
}

pub(super) struct OrderedChildren(pub(super) Entity);

impl Command for OrderedChildren {
    type Out = Result<Vec<Entity>, std::convert::Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let mut children = world
            .get::<Children>(self.0)
            .map(|children| children.iter().collect::<Vec<_>>())
            .unwrap_or_default();
        children.sort_by_key(|child| {
            (
                world
                    .get::<vmux_ecs::Order>(*child)
                    .map_or(u32::MAX, |order| order.0),
                child.to_bits(),
            )
        });
        Ok(children)
    }
}

pub(super) struct FirstLeaf(pub(super) Entity);

impl Command for FirstLeaf {
    type Out = Result<Option<Entity>, std::convert::Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let mut pending = vec![self.0];
        while let Some(node) = pending.pop() {
            if world.get::<crate::pane::Pane>(node).is_some()
                && world.get::<crate::pane::PaneSplit>(node).is_none()
            {
                return Ok(Some(node));
            }
            if let Some(children) = world.get::<Children>(node) {
                pending.extend(children.iter().rev());
            }
        }
        Ok(None)
    }
}

pub(super) struct FocusRestored(pub(super) Entity);

impl Command for FocusRestored {
    type Out = ();

    fn apply(self, world: &mut World) {
        let mut current = self.0;
        for _ in 0..128 {
            world
                .entity_mut(current)
                .insert(vmux_ecs::LastActivatedAt::now());
            let Some(parent) = world.get::<ChildOf>(current) else {
                break;
            };
            current = parent.parent();
            if world.get::<crate::space::Space>(current).is_some() {
                break;
            }
        }
    }
}

pub(super) struct AllocatePages {
    pub(super) operation: Entity,
    pub(super) leaf: Entity,
    pub(super) live: Entity,
}

impl Command for AllocatePages {
    type Out = ();

    fn apply(self, world: &mut World) {
        for archive in OrderedChildren(self.leaf).apply(world).unwrap() {
            let Some(page) = world.get::<vmux_contract::ArchivedPage>(archive).cloned() else {
                continue;
            };
            let active = world.get::<vmux_ecs::Active>(archive).is_some();
            let stack = world
                .spawn((
                    crate::stack::StackBundle::default(),
                    ChildOf(self.live),
                    ScaffoldOwner(self.operation),
                ))
                .id();
            world.entity_mut(stack).insert((
                vmux_ecs::PageMetadata {
                    url: page.url,
                    title: page.title,
                    ..Default::default()
                },
                vmux_ecs::LastActivatedAt(if active {
                    vmux_ecs::UnixMillis::now().0
                } else {
                    0
                }),
            ));
            world.entity_mut(archive).insert(RestoreBinding {
                operation: self.operation,
                live: stack,
            });
            let index = world
                .get::<vmux_ecs::Order>(archive)
                .map_or(usize::MAX, |order| order.0 as usize);
            InsertChildAt::<crate::stack::Stack>(self.live, stack, index, PhantomData).apply(world);
        }
    }
}

pub(super) struct InsertChildAt<T>(
    pub(super) Entity,
    pub(super) Entity,
    pub(super) usize,
    pub(super) PhantomData<T>,
);

impl<T: Component> Command for InsertChildAt<T> {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Self(parent, node, index, _) = self;
        let children = world
            .get::<Children>(parent)
            .map(|children| {
                children
                    .iter()
                    .filter(|child| *child != node)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let positions = children
            .iter()
            .enumerate()
            .filter_map(|(position, child)| world.get::<T>(*child).is_some().then_some(position))
            .collect::<Vec<_>>();
        let position = positions.get(index).copied().unwrap_or(children.len());
        world.entity_mut(parent).insert_children(position, &[node]);
    }
}

pub(super) struct InSpace(pub(super) Entity, pub(super) Entity);

impl Command for InSpace {
    type Out = Result<bool, std::convert::Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let mut current = self.0;
        for _ in 0..128 {
            if world
                .get::<crate::presentation::Retiring>(current)
                .is_some()
            {
                return Ok(false);
            }
            let Some(parent) = world.get::<ChildOf>(current) else {
                return Ok(false);
            };
            current = parent.parent();
            if current == self.1 {
                return Ok(world.get::<crate::presentation::Retiring>(self.1).is_none());
            }
        }
        Ok(false)
    }
}

pub(super) struct ApplyWeight(pub(super) Entity, pub(super) f32);

impl Command for ApplyWeight {
    type Out = ();

    fn apply(self, world: &mut World) {
        let mut entity = world.entity_mut(self.0);
        entity.insert(crate::pane::PaneSize { flex_grow: self.1 });
        if let Some(mut node) = entity.get_mut::<vmux_flex::Node>() {
            node.flex_grow = self.1;
        }
    }
}

pub(super) struct RefuseRestore {
    pub(super) operation: Entity,
    pub(super) error: String,
}

impl Command for RefuseRestore {
    type Out = ();

    fn apply(self, world: &mut World) {
        let op_error = vmux_ecs::OperationError::new(self.error)
            .unwrap_or_else(|_| vmux_ecs::OperationError::new("archive restore failed").unwrap());
        world
            .entity_mut(self.operation)
            .remove::<(Pending, Prepared, Allocated)>()
            .insert((vmux_ecs::OperationState::Failed, op_error));
    }
}

pub(super) struct ArchivedPages(pub(super) Entity);

impl Command for ArchivedPages {
    type Out = Result<Vec<Entity>, std::convert::Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let mut nodes = vec![self.0];
        let mut pages = Vec::new();
        while let Some(node) = nodes.pop() {
            if world.get::<vmux_contract::ArchivedPage>(node).is_some() {
                pages.push(node);
            }
            nodes.extend(
                OrderedChildren(node)
                    .apply(world)
                    .unwrap()
                    .into_iter()
                    .rev(),
            );
        }
        Ok(pages)
    }
}

pub(super) struct ValidateRestore {
    pub(super) intent: RestoreIntent,
    pub(super) operation: Entity,
}

impl Command for ValidateRestore {
    type Out = Result<(), String>;

    fn apply(self, world: &mut World) -> Result<(), String> {
        let Self { intent, operation } = self;
        if world
            .get::<vmux_ecs::OperationState>(operation)
            .is_none_or(|state| {
                !matches!(
                    state,
                    vmux_ecs::OperationState::Pending | vmux_ecs::OperationState::Running
                )
            })
        {
            return Err("archive restore was canceled".into());
        }
        if world.get::<Root>(intent.root).is_none()
            || world
                .get::<Claimed>(intent.root)
                .is_none_or(|claim| claim.0 != operation)
        {
            return Err("archive identity or claim changed".into());
        }
        if world.get::<crate::space::Space>(intent.space).is_none()
            || world.get::<Window>(intent.window).is_none()
        {
            return Err("archive restore Space or Window retired".into());
        }
        let mut current = intent.space;
        let mut window = None;
        for _ in 0..128 {
            if let Some(host) = world.get::<HostWindow>(current) {
                window = Some(host.0);
                break;
            }
            let Some(parent) = world.get::<ChildOf>(current) else {
                break;
            };
            current = parent.parent();
        }
        if window.is_some_and(|window| window != intent.window)
            || (intent.window_bound && window.is_none())
        {
            return Err("archive restore Space changed windows".into());
        }
        Ok(())
    }
}

pub(super) struct ValidateTopology(pub(super) Entity);

impl Command for ValidateTopology {
    type Out = Result<(), String>;

    fn apply(self, world: &mut World) -> Result<(), String> {
        let root = self.0;
        let mut topology = world.query::<(
            Option<&Id>,
            Option<&Weight>,
            Has<Split>,
            Has<Leaf>,
            Has<Slot>,
        )>();
        let mut nodes = vec![root];
        let mut visited = std::collections::BTreeSet::new();
        let mut ids = std::collections::BTreeSet::new();
        let mut pages = 0;
        while let Some(node) = nodes.pop() {
            let Ok((id, weight, split, leaf, slot)) = topology.get(world, node) else {
                return Err("archive node is missing".into());
            };
            if !visited.insert(node) || world.get::<InvalidTopology>(node).is_some() {
                return Err("archive topology is invalid or cyclic".into());
            }
            if let Some(weight) = weight
                && (!weight.0.is_finite() || weight.0 <= 0.0)
            {
                return Err("archive node weight is invalid".into());
            }
            if node != root && !slot && world.get::<vmux_contract::ArchivedPage>(node).is_none() {
                let Some(id) = id else {
                    return Err("archive node identity is missing".into());
                };
                if id.0.is_empty() || !ids.insert(id.0.as_str()) {
                    return Err("archive node identity conflicts".into());
                }
                if split == leaf {
                    return Err("archive node kind is invalid".into());
                }
            }
            if world.get::<vmux_contract::ArchivedPage>(node).is_some() {
                pages += 1;
                if world
                    .get::<ChildOf>(node)
                    .is_none_or(|parent| world.get::<Leaf>(parent.parent()).is_none())
                {
                    return Err("archive page has no leaf owner".into());
                }
            }
            let mut orders = std::collections::BTreeSet::new();
            if let Some(children) = world.get::<Children>(node) {
                for child in children.iter() {
                    if world.get::<vmux_contract::ArchivedPage>(node).is_some() {
                        continue;
                    }
                    let Some(order) = world.get::<vmux_ecs::Order>(child) else {
                        return Err("archive node order is missing".into());
                    };
                    if !orders.insert(order.0) {
                        return Err("archive sibling order conflicts".into());
                    }
                    nodes.push(child);
                }
            }
        }
        if pages == 0 {
            return Err("archive has no pages".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_app::prelude::{App, Plugin};
    use bevy_ecs::lifecycle::Add;
    use bevy_ecs::prelude::{Commands, Entity, Name, On, Query, With};

    struct RestoreFixture {
        app: App,
        archive: Entity,
        window: Entity,
        space: Entity,
    }

    impl RestoreFixture {
        fn new() -> Self {
            let mut app = App::new();
            app.add_plugins(super::super::ArchivePlugin);
            let window = app
                .world_mut()
                .spawn((Window::default(), bevy_window::PrimaryWindow))
                .id();
            let space = app
                .world_mut()
                .spawn((
                    crate::space::Space,
                    crate::space::SpaceId("restore-test".into()),
                ))
                .id();
            let archive = app
                .world_mut()
                .spawn(vmux_contract::ArchivedPage {
                    url: "https://retained.example".into(),
                    space_id: "restore-test".into(),
                    closed_at: vmux_ecs::UnixMillis::now().0,
                    ..Default::default()
                })
                .id();
            app.update();
            Self {
                app,
                archive,
                window,
                space,
            }
        }

        fn restore(&mut self) {
            let leaf = self
                .app
                .world()
                .get::<ChildOf>(self.archive)
                .unwrap()
                .parent();
            let root = self.app.world().get::<ChildOf>(leaf).unwrap().parent();
            let operation = self
                .app
                .world_mut()
                .spawn(vmux_ecs::OperationBundle::try_new("archive.restore").unwrap())
                .id();
            let window_bound = self.app.world().get::<HostWindow>(self.space).is_some();
            self.app.world_mut().trigger(RestoreRequest {
                operation,
                root,
                space: self.space,
                window: self.window,
                origin_matches: true,
                window_bound,
            });
            self.app.update();
        }

        fn assert_retained(&mut self) {
            assert_eq!(
                self.app
                    .world()
                    .get::<vmux_contract::ArchivedPage>(self.archive)
                    .unwrap()
                    .url,
                "https://retained.example"
            );
            assert_eq!(
                self.app
                    .world_mut()
                    .query_filtered::<Entity, With<crate::stack::Stack>>()
                    .iter(self.app.world())
                    .count(),
                0
            );
            assert_eq!(
                self.app
                    .world_mut()
                    .query_filtered::<Entity, With<Claimed>>()
                    .iter(self.app.world())
                    .count(),
                0
            );
            assert_eq!(
                self.app
                    .world_mut()
                    .query_filtered::<Entity, With<ScaffoldOwner>>()
                    .iter(self.app.world())
                    .count(),
                0
            );
        }
    }

    #[derive(Resource)]
    struct CancelOnAllocated;

    #[derive(Resource)]
    struct DisconnectOnAllocated;

    #[derive(Resource)]
    struct OccupyOnAllocated;

    struct RestoreInterferencePlugin;

    impl Plugin for RestoreInterferencePlugin {
        fn build(&self, app: &mut App) {
            app.add_observer(cancel)
                .add_observer(disconnect)
                .add_observer(occupy);
        }
    }

    fn cancel(
        added: On<Add<Allocated>>,
        enabled: Option<Res<CancelOnAllocated>>,
        mut commands: Commands,
    ) {
        if enabled.is_none() {
            return;
        }
        commands
            .entity(added.entity)
            .insert(vmux_ecs::OperationState::Canceled);
    }

    fn disconnect(
        added: On<Add<Allocated>>,
        enabled: Option<Res<DisconnectOnAllocated>>,
        pages: Query<(Entity, &RestoreBinding), With<vmux_contract::ArchivedPage>>,
        mut commands: Commands,
    ) {
        if enabled.is_none() {
            return;
        }
        for (page, binding) in &pages {
            if binding.operation == added.entity {
                commands.entity(page).remove::<RestoreBinding>();
                break;
            }
        }
    }

    fn occupy(
        added: On<Add<Allocated>>,
        enabled: Option<Res<OccupyOnAllocated>>,
        pages: Query<&RestoreBinding, With<vmux_contract::ArchivedPage>>,
        mut commands: Commands,
    ) {
        if enabled.is_none() {
            return;
        }
        for binding in &pages {
            if binding.operation == added.entity {
                commands.spawn((
                    Name::new("authored during allocation"),
                    ChildOf(binding.live),
                ));
                break;
            }
        }
    }

    #[test]
    fn a_restore_target_adopted_by_another_owner_is_retained_without_overwriting_it() {
        let mut fixture = RestoreFixture::new();
        fixture
            .app
            .insert_resource(OccupyOnAllocated)
            .add_plugins(RestoreInterferencePlugin);
        fixture.restore();
        assert!(
            fixture
                .app
                .world()
                .get::<vmux_contract::ArchivedPage>(fixture.archive)
                .is_some()
        );
        let (_, parent) = fixture
            .app
            .world_mut()
            .query::<(&Name, &ChildOf)>()
            .iter(fixture.app.world())
            .find(|(name, _)| name.as_str() == "authored during allocation")
            .unwrap();
        let stack = parent.parent();
        assert!(
            fixture
                .app
                .world()
                .get::<crate::stack::Stack>(stack)
                .is_some()
        );
        assert!(fixture.app.world().get::<ScaffoldOwner>(stack).is_none());
        assert_eq!(
            fixture
                .app
                .world_mut()
                .query::<&Claimed>()
                .iter(fixture.app.world())
                .count(),
            0
        );
    }

    #[test]
    fn canceled_allocated_restore_retains_archive_and_removes_only_empty_scaffolding() {
        let mut fixture = RestoreFixture::new();
        fixture
            .app
            .insert_resource(CancelOnAllocated)
            .add_plugins(RestoreInterferencePlugin);
        fixture.restore();
        fixture.assert_retained();
    }

    #[test]
    fn incomplete_page_mapping_refuses_without_consuming_the_archive() {
        let mut fixture = RestoreFixture::new();
        fixture
            .app
            .insert_resource(DisconnectOnAllocated)
            .add_plugins(RestoreInterferencePlugin);
        fixture.restore();
        fixture.assert_retained();
    }
}

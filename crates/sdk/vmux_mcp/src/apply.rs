use std::collections::HashSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationBundle, OperationRetained, OperationState, OperationTarget, Order};

use crate::dotfiles::{AppliedEnabledDotfiles, ApplyEnabledDotfiles};
use vmux_tool::catalog::{Catalog, Item, ItemData};
use vmux_tool::observation::PackageProvider;
use vmux_tool::state::{ApplyRequest, InstallRequest, Item as StateItem, Status, ToolsSnapshot};
use vmux_tool::tool_inventory::Registry;
use vmux_tool::{
    ExternalToolOperation, OperationFailed, OperationFinished, OperationSpec, OperationSucceeded,
    ProviderId, Store, StoreOperation, ToolOperationRouteSet, ToolProviderTarget, ToolStoreTarget,
    ToolTaskSet,
};

pub(crate) struct ApplyPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ApplyPhase {
    Install,
    Finish,
}

impl Plugin for ApplyPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (ApplyPhase::Install, ApplyPhase::Finish)
                .chain()
                .after(ToolTaskSet::Apply),
        )
        .add_systems(Update, route.in_set(ToolOperationRouteSet))
        .add_systems(
            Update,
            (cancel, next, collect).chain().in_set(ApplyPhase::Install),
        )
        .add_systems(Update, (link, finish).chain().in_set(ApplyPhase::Finish))
        .add_systems(PostUpdate, release.after(vmux_job::JobSet::Cleanup));
    }
}

#[derive(Component)]
struct Apply {
    store: Entity,
    captured: Store,
    release: bool,
    installed: usize,
    linked: usize,
}

#[derive(Component)]
struct Install;

#[derive(Component)]
struct Link;

#[derive(Component)]
struct Started;

#[derive(Component)]
struct Counted;

#[derive(Component)]
struct Linking;

#[derive(Component)]
struct Finished;

fn route(
    requests: Populated<
        (
            Entity,
            &ToolStoreTarget,
            &OperationState,
            Has<OperationRetained>,
        ),
        (
            With<OperationSpec<ApplyRequest>>,
            Without<Apply>,
            Without<OperationFinished>,
        ),
    >,
    registry: Single<(Entity, &Catalog), With<Registry>>,
    stores: Query<&Store>,
    providers: Query<(Entity, &ProviderId), With<PackageProvider>>,
    items: Query<ItemData, With<Item>>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let (registry, catalog) = *registry;
    if !catalog.loaded {
        return;
    }
    let collected: Vec<(u32, StateItem)> = items
        .iter()
        .filter(|row| row.parent.parent() == registry)
        .map(|row| {
            (
                row.order.0,
                StateItem::from((
                    row.provider,
                    row.id,
                    row.name,
                    row.version,
                    row.icon,
                    row.detail,
                    row.status,
                    row.operations,
                    row.managed,
                )),
            )
        })
        .collect();
    let snapshot = ToolsSnapshot::from((catalog, collected.as_slice()));
    for (entity, target, state, retained) in &requests {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let Ok(store) = stores.get(Entity::from(*target)) else {
            continue;
        };
        let mut order = 0;
        for category in &snapshot.categories {
            for item in &category.items {
                if !item.managed || item.status != Status::Missing {
                    continue;
                }
                if !providers
                    .iter()
                    .any(|(_, provider)| provider.0 == item.provider)
                {
                    continue;
                }
                commands.spawn((
                    Name::new(format!("Install {}", item.id)),
                    OperationBundle::named("tools.package.install"),
                    Install,
                    Order(order),
                    ChildOf(entity),
                    OperationRetained,
                    OperationSpec(InstallRequest {
                        provider: item.provider.clone(),
                        id: item.id.clone(),
                    }),
                ));
                order += 1;
            }
        }
        commands
            .entity(entity)
            .remove::<ExternalToolOperation>()
            .insert((
                StoreOperation,
                OperationRetained,
                OperationState::Running,
                Apply {
                    store: Entity::from(*target),
                    captured: store.clone(),
                    release: !retained,
                    installed: 0,
                    linked: 0,
                },
            ));
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn cancel(
    parents: Query<(&Apply, &OperationState)>,
    stores: Query<&Store>,
    mut children: Query<
        (&ChildOf, &mut OperationState),
        (
            Or<(With<Install>, With<Link>)>,
            Without<Counted>,
            Without<Apply>,
        ),
    >,
) {
    for (parent, mut state) in &mut children {
        let valid = parents.get(parent.parent()).is_ok_and(|(apply, state)| {
            matches!(state, OperationState::Pending | OperationState::Running)
                && stores
                    .get(apply.store)
                    .is_ok_and(|current| *current == apply.captured)
        });
        if !valid && matches!(*state, OperationState::Pending | OperationState::Running) {
            *state = OperationState::Canceled;
        }
    }
}

fn next(
    parents: Query<(Entity, &Apply, &OperationState), Without<Finished>>,
    children: Query<
        (
            Entity,
            &ChildOf,
            &Order,
            &OperationSpec<InstallRequest>,
            Has<Started>,
            Has<Counted>,
        ),
        With<Install>,
    >,
    providers: Query<(Entity, &ProviderId)>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    for (parent, apply, state) in &parents {
        if *state != OperationState::Running {
            continue;
        }
        let mut candidate = None;
        let mut running = false;
        for (entity, owner, order, request, started, counted) in &children {
            if owner.parent() != parent || counted {
                continue;
            }
            if started {
                running = true;
                break;
            }
            if candidate
                .as_ref()
                .is_none_or(|(_, current, _)| order.0 < *current)
            {
                candidate = Some((entity, order.0, request));
            }
        }
        if running {
            continue;
        }
        let Some((entity, _, request)) = candidate else {
            continue;
        };
        let provider = providers
            .iter()
            .find(|(_, provider)| provider.0 == request.0.provider)
            .map(|(entity, _)| entity);
        let Some(provider) = provider else {
            commands.entity(entity).insert((
                Started,
                OperationFailed("tool provider is unavailable".into()),
                OperationFinished,
            ));
            continue;
        };
        commands.entity(entity).insert((
            Started,
            ToolStoreTarget::new(apply.store),
            ToolProviderTarget::new(provider),
        ));
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn collect(
    children: Query<
        (
            Entity,
            &ChildOf,
            &OperationState,
            Option<&OperationSucceeded>,
            Option<&OperationFailed>,
            Option<&AppliedEnabledDotfiles>,
            Has<Install>,
            Has<OperationFinished>,
        ),
        (Or<(With<Install>, With<Link>)>, Without<Counted>),
    >,
    mut parents: Query<(Entity, &mut Apply, &OperationState)>,
    mut commands: Commands,
) {
    for (entity, parent, state, success, failure, linked, install, finished) in &children {
        let Ok((owner, mut apply, parent_state)) = parents.get_mut(parent.parent()) else {
            continue;
        };
        if !finished && linked.is_none() && *state != OperationState::Canceled {
            continue;
        }
        commands.entity(entity).insert(Counted);
        if let Some(linked) = linked {
            apply.linked += linked.files;
            commands
                .entity(entity)
                .insert((OperationFinished, OperationState::Succeeded));
        } else if success.is_some() && install {
            apply.installed += 1;
        }
        if *parent_state != OperationState::Running {
            continue;
        }
        let error = failure.map(|failure| failure.0.clone()).or_else(|| {
            (*state == OperationState::Canceled).then(|| "tool apply operation canceled".into())
        });
        if let Some(error) = error {
            commands.entity(owner).insert((
                OperationState::Failed,
                Finished,
                OperationFailed(error),
                OperationFinished,
            ));
        }
    }
}

fn link(
    parents: Query<(Entity, &Apply, &OperationState), (Without<Linking>, Without<Finished>)>,
    installs: Query<(&ChildOf, Has<Counted>), With<Install>>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    for (entity, apply, state) in &parents {
        if *state != OperationState::Running
            || installs
                .iter()
                .any(|(parent, counted)| parent.parent() == entity && !counted)
        {
            continue;
        }
        commands.entity(entity).insert(Linking);
        commands.spawn((
            Name::new("Apply enabled dotfiles"),
            Link,
            ChildOf(entity),
            OperationRetained,
            OperationBundle::named("tools.dotfiles.apply"),
            ToolStoreTarget::new(apply.store),
            OperationTarget::new(apply.store),
            ApplyEnabledDotfiles,
        ));
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn finish(
    parents: Query<(Entity, &Apply, &OperationState), (With<Linking>, Without<Finished>)>,
    children: Query<(&ChildOf, Has<Counted>), Or<(With<Install>, With<Link>)>>,
    mut commands: Commands,
) {
    for (entity, apply, state) in &parents {
        if *state != OperationState::Running
            || children
                .iter()
                .any(|(parent, counted)| parent.parent() == entity && !counted)
        {
            continue;
        }
        commands.entity(entity).insert((
            OperationState::Succeeded,
            Finished,
            OperationSucceeded(format!(
                "installed {} package(s), linked {} file(s)",
                apply.installed, apply.linked
            )),
            OperationFinished,
        ));
    }
}

fn release(
    parents: Query<(Entity, &Apply, &OperationState, Option<&Children>)>,
    native: Query<&OperationTarget, With<vmux_job::Capture>>,
    hierarchy: Query<(&ChildOf, Option<&OperationTarget>)>,
    targets: Query<&OperationTarget>,
    stores: Query<&Store>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    for (entity, apply, state, children) in &parents {
        if matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        if stores
            .get(apply.store)
            .is_ok_and(|store| bool::from(&store.execution))
        {
            continue;
        }
        let pending = native.iter().any(|target| {
            let mut current = target.entity();
            let mut visited = HashSet::new();
            while visited.insert(current) {
                if current == entity {
                    return true;
                }
                if let Ok((parent, _)) = hierarchy.get(current) {
                    current = parent.parent();
                } else if let Ok(target) = targets.get(current) {
                    current = target.entity();
                } else {
                    break;
                }
            }
            false
        });
        if pending {
            continue;
        }
        if let Some(children) = children {
            for child in children.iter() {
                commands.entity(child).despawn();
            }
        }
        let mut parent = commands.entity(entity);
        parent.remove::<Apply>();
        if apply.release {
            parent.remove::<OperationRetained>();
        }
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use bevy_app::prelude::{App, Plugin, Update};
    use bevy_ecs::prelude::{Add, Commands, Entity, On, Query, ResMut, Resource, With, Without};
    use vmux_ecs::time::TimePlugin;
    use vmux_tool::catalog::{Catalog, CatalogPlugin, Received};
    use vmux_tool::state::{Category, Item, Provider, ToolsSnapshot};

    use super::*;

    #[derive(Resource, Default)]
    struct Effects {
        installs: Vec<String>,
        permitted: usize,
        links: usize,
    }

    struct FulfillmentPlugin;

    impl Plugin for FulfillmentPlugin {
        fn build(&self, app: &mut App) {
            app.add_observer(observe).add_systems(Update, fulfill);
        }
    }

    fn observe(
        trigger: On<Add<ToolStoreTarget>>,
        requests: Query<&OperationSpec<InstallRequest>>,
        mut effects: ResMut<Effects>,
    ) {
        if let Ok(request) = requests.get(trigger.event_target()) {
            effects
                .installs
                .push(format!("{}:{}", request.0.provider.0, request.0.id));
        }
    }

    fn fulfill(
        installs: Query<
            (Entity, &OperationSpec<InstallRequest>, &OperationState),
            (With<ToolStoreTarget>, Without<OperationFinished>),
        >,
        links: Query<Entity, (With<ApplyEnabledDotfiles>, Without<AppliedEnabledDotfiles>)>,
        mut effects: ResMut<Effects>,
        mut commands: Commands,
    ) {
        for (entity, request, state) in &installs {
            if *state == OperationState::Canceled {
                continue;
            }
            let key = format!("{}:{}", request.0.provider.0, request.0.id);
            let permitted = effects
                .installs
                .iter()
                .take(effects.permitted)
                .any(|item| *item == key);
            if permitted {
                commands.entity(entity).insert((
                    OperationState::Succeeded,
                    OperationSucceeded("installed".into()),
                    OperationFinished,
                ));
            }
        }
        for entity in &links {
            effects.links += 1;
            commands
                .entity(entity)
                .insert(AppliedEnabledDotfiles { files: 2 });
        }
    }

    struct Fixture {
        app: App,
        operation: Entity,
        _directory: tempfile::TempDir,
    }

    impl Fixture {
        fn new() -> Self {
            let mut app = App::new();
            app.init_resource::<Effects>().add_plugins((
                TimePlugin,
                vmux_ecs::OperationPlugin,
                CatalogPlugin,
                ApplyPlugin,
                FulfillmentPlugin,
            ));
            let directory = tempfile::tempdir().unwrap();
            let store = app
                .world_mut()
                .spawn((
                    Registry::default(),
                    Catalog::default(),
                    Store::from((
                        directory.path().join("config"),
                        directory.path().join("home"),
                    )),
                ))
                .id();
            let npm = Provider::new("npm");
            let acp = Provider::new("acp");
            app.world_mut()
                .spawn((ProviderId(npm.clone()), PackageProvider));
            app.world_mut()
                .spawn((ProviderId(acp.clone()), PackageProvider));
            app.world_mut().trigger(Received {
                entity: store,
                snapshot: ToolsSnapshot {
                    loaded: true,
                    categories: vec![
                        Category {
                            provider: npm.clone(),
                            items: vec![
                                Item {
                                    provider: npm.clone(),
                                    id: "first".into(),
                                    name: "first".into(),
                                    icon: None,
                                    version: None,
                                    detail: String::new(),
                                    status: Status::Missing,
                                    managed: true,
                                    operations: Vec::new(),
                                },
                                Item {
                                    provider: npm.clone(),
                                    id: "unmanaged".into(),
                                    name: "unmanaged".into(),
                                    icon: None,
                                    version: None,
                                    detail: String::new(),
                                    status: Status::Missing,
                                    managed: false,
                                    operations: Vec::new(),
                                },
                            ],
                        },
                        Category {
                            provider: acp.clone(),
                            items: vec![Item {
                                provider: acp.clone(),
                                id: "second".into(),
                                name: "second".into(),
                                icon: None,
                                version: None,
                                detail: String::new(),
                                status: Status::Missing,
                                managed: true,
                                operations: Vec::new(),
                            }],
                        },
                    ],
                    ..Default::default()
                },
            });
            app.world_mut().flush();
            let operation = app
                .world_mut()
                .spawn((
                    OperationBundle::named("test.tools.apply"),
                    ToolStoreTarget::new(store),
                    OperationSpec(ApplyRequest { provider: npm }),
                ))
                .id();
            Self {
                app,
                operation,
                _directory: directory,
            }
        }

        fn until(&mut self, predicate: impl Fn(&App) -> bool) {
            let deadline = Instant::now() + Duration::from_secs(3);
            while !predicate(&self.app) {
                self.app.update();
                assert!(Instant::now() < deadline, "apply did not progress");
            }
        }
    }

    #[test]
    fn apply_routes_package_requests_without_operator_callbacks_and_waits_between_steps() {
        let mut fixture = Fixture::new();
        fixture.until(|app| app.world().resource::<Effects>().installs.len() == 1);
        for _ in 0..3 {
            fixture.app.update();
        }
        assert_eq!(
            fixture.app.world().resource::<Effects>().installs,
            vec!["npm:first"]
        );
        assert_eq!(fixture.app.world().resource::<Effects>().links, 0);
        fixture.app.world_mut().resource_mut::<Effects>().permitted = 1;
        fixture.until(|app| app.world().resource::<Effects>().installs.len() == 2);
        assert_eq!(
            fixture.app.world().resource::<Effects>().installs,
            vec!["npm:first", "acp:second"]
        );
        assert_eq!(fixture.app.world().resource::<Effects>().links, 0);
        fixture.app.world_mut().resource_mut::<Effects>().permitted = 2;
        let operation = fixture.operation;
        fixture.until(|app| app.world().get::<OperationFinished>(operation).is_some());
        assert_eq!(fixture.app.world().resource::<Effects>().links, 1);
        assert!(
            fixture
                .app
                .world()
                .get::<OperationSucceeded>(fixture.operation)
                .is_some()
        );
    }

    #[test]
    fn canceled_apply_does_not_start_queued_installs_or_dotfile_work() {
        let mut fixture = Fixture::new();
        fixture.until(|app| app.world().resource::<Effects>().installs.len() == 1);
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.operation)
            .insert(OperationState::Canceled);
        fixture.app.update();
        fixture.app.world_mut().resource_mut::<Effects>().permitted = 2;
        for _ in 0..5 {
            fixture.app.update();
        }
        assert_eq!(
            fixture.app.world().resource::<Effects>().installs,
            vec!["npm:first"]
        );
        assert_eq!(fixture.app.world().resource::<Effects>().links, 0);
        assert!(
            fixture
                .app
                .world()
                .get::<OperationSucceeded>(fixture.operation)
                .is_none()
        );
    }
}

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use bevy_ecs::lifecycle::Remove;

use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{
    Added, Changed, ChildOf, Commands, Component, Entity, EntityEvent, Has, IntoScheduleConfigs,
    Name, On, Or, Query, SystemSet, With,
};
use bevy_ecs::query::QueryData;
use vmux_ecs::RegistrationOrder;

use crate::ProviderId;
use crate::state::{
    Category, Item as StateItem, OperationKind, Provider, ProviderMetadata, Status as StateStatus,
    ToolsSnapshot, ToolsView,
};

pub struct CatalogPlugin;

impl Plugin for CatalogPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(replace)
            .add_observer(remove)
            .add_systems(Update, track.before(ProjectionSet));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProjectionSet;

#[derive(Component, Default)]
pub struct Catalog {
    pub revision: u64,
    pub loaded: bool,
    pub root: String,
    pub providers: Vec<ProviderMetadata>,
    categories: Vec<Provider>,
    error: String,
}

#[derive(EntityEvent)]
pub struct Received {
    #[event_target]
    pub entity: Entity,
    pub snapshot: ToolsSnapshot,
}

#[derive(Component)]
pub struct Item;

#[derive(Component)]
#[vmux_api::string_id]
pub struct Id(pub String);

#[derive(Component)]
pub struct Version(pub Option<String>);

#[derive(Component)]
pub struct Icon(pub Option<String>);

#[derive(Component)]
pub struct Detail(pub String);

#[derive(Component)]
pub struct Status(pub StateStatus);

#[derive(Component)]
pub struct Managed;

#[derive(Component)]
pub struct Operations(pub Vec<OperationKind>);

#[derive(QueryData)]
pub struct ItemData {
    pub entity: Entity,
    pub provider: &'static ProviderId,
    pub id: &'static Id,
    pub name: &'static Name,
    pub order: &'static RegistrationOrder,
    pub version: &'static Version,
    pub icon: &'static Icon,
    pub detail: &'static Detail,
    pub status: &'static Status,
    pub operations: &'static Operations,
    pub managed: Has<Managed>,
    pub parent: &'static ChildOf,
}

impl
    From<(
        &ProviderId,
        &Id,
        &Name,
        &Version,
        &Icon,
        &Detail,
        &Status,
        &Operations,
        bool,
    )> for StateItem
{
    fn from(
        (provider, id, name, version, icon, detail, status, operations, managed): (
            &ProviderId,
            &Id,
            &Name,
            &Version,
            &Icon,
            &Detail,
            &Status,
            &Operations,
            bool,
        ),
    ) -> Self {
        Self {
            provider: provider.0.clone(),
            id: id.0.clone(),
            name: name.as_str().to_string(),
            icon: icon.0.clone(),
            version: version.0.clone(),
            detail: detail.0.clone(),
            status: status.0,
            managed,
            operations: operations.0.clone(),
        }
    }
}

impl From<(&Catalog, &str, &str, &[(u32, StateItem)])> for ToolsView {
    fn from((catalog, route, query, items): (&Catalog, &str, &str, &[(u32, StateItem)])) -> Self {
        let route = if route.is_empty() {
            catalog
                .providers
                .first()
                .map(|p| p.route.as_str())
                .unwrap_or_default()
        } else {
            route
        };
        let mut view = Self {
            route: route.to_string(),
            query: query.to_string(),
            show_brewfile: catalog
                .providers
                .iter()
                .any(|p| p.route == route && p.brewfile),
            ..Default::default()
        };
        if let Some(p) = catalog.providers.iter().find(|p| p.route == route) {
            view.route_title = p.route_title.clone();
            view.route_title_message_id = p.route_title_message_id.clone();
            view.apply_provider = p.apply.then(|| p.provider.clone());
        }
        if route == "mcp" && !catalog.root.is_empty() {
            let root = Path::new(&catalog.root);
            let mcp = root.parent().unwrap_or(root).join("mcp.ron");
            view.mcp_config = mcp.to_string_lossy().into_owned();
        }
        let query = query.trim().to_ascii_lowercase();
        for id in &catalog.categories {
            let Some(meta) = catalog.providers.iter().find(|p| &p.provider == id) else {
                continue;
            };
            if meta.route != route {
                continue;
            }
            let mut entries = Vec::new();
            for (order, item) in items {
                if &item.provider != id {
                    continue;
                }
                let lower = item.name.to_ascii_lowercase();
                if !query.is_empty()
                    && !lower.contains(&query)
                    && !item.id.to_ascii_lowercase().contains(&query)
                    && !item.detail.to_ascii_lowercase().contains(&query)
                    && !meta.title.to_ascii_lowercase().contains(&query)
                {
                    continue;
                }
                entries.push((
                    (u8::from(item.status), !item.managed, lower, *order),
                    item.clone(),
                ));
            }
            if entries.is_empty() {
                continue;
            }
            entries.sort_by(|left, right| left.0.cmp(&right.0));
            view.visible_count += entries.len() as u32;
            view.categories.push(Category {
                provider: id.clone(),
                items: entries.into_iter().map(|(_, item)| item).collect(),
            });
        }
        view
    }
}

impl From<(&Catalog, &[(u32, StateItem)])> for ToolsSnapshot {
    fn from((catalog, items): (&Catalog, &[(u32, StateItem)])) -> Self {
        let mut snapshot = Self {
            loaded: catalog.loaded,
            root: catalog.root.clone(),
            providers: catalog.providers.clone(),
            error: catalog.error.clone(),
            ..Default::default()
        };
        let mut categories = BTreeMap::<Provider, Vec<(u32, StateItem)>>::new();
        for (order, item) in items {
            match item.status {
                StateStatus::Installed => snapshot.installed += 1,
                StateStatus::Outdated => {
                    snapshot.installed += 1;
                    snapshot.updates += 1;
                }
                StateStatus::Conflict => snapshot.conflicts += 1,
                _ => {}
            }
            categories
                .entry(item.provider.clone())
                .or_default()
                .push((*order, item.clone()));
        }
        for provider in &catalog.categories {
            let mut entries = categories.remove(provider).unwrap_or_default();
            entries.sort_by_key(|(order, _)| *order);
            snapshot.categories.push(Category {
                provider: provider.clone(),
                items: entries.into_iter().map(|(_, item)| item).collect(),
            });
        }
        snapshot
    }
}

fn replace(
    trigger: On<Received>,
    mut catalogs: Query<&mut Catalog>,
    items: Query<(Entity, &ProviderId, &Id, &ChildOf), With<Item>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let Ok(mut catalog) = catalogs.get_mut(event.entity) else {
        return;
    };
    let mut existing = HashMap::new();
    for (entity, provider, id, parent) in &items {
        if parent.parent() == event.entity {
            existing.insert((provider.0.clone(), id.0.clone()), entity);
        }
    }
    let mut seen = HashSet::new();
    let mut categories = Vec::new();
    for category in &event.snapshot.categories {
        categories.push(category.provider.clone());
        for (order, item) in category.items.iter().enumerate() {
            let key = (item.provider.clone(), item.id.clone());
            if !seen.insert(key.clone()) {
                continue;
            }
            let fields = (
                Name::new(item.name.clone()),
                ProviderId(item.provider.clone()),
                Id(item.id.clone()),
                RegistrationOrder(order as u32),
                Version(item.version.clone()),
                Icon(item.icon.clone()),
                Detail(item.detail.clone()),
                Status(item.status),
                Operations(item.operations.clone()),
            );
            match existing.remove(&key) {
                Some(entity) => {
                    let mut item_entity = commands.entity(entity);
                    item_entity.insert(fields);
                    if item.managed {
                        item_entity.insert(Managed);
                    } else {
                        item_entity.remove::<Managed>();
                    }
                }
                None => {
                    if item.managed {
                        commands.spawn((fields, Managed, ChildOf(event.entity), Item));
                    } else {
                        commands.spawn((fields, ChildOf(event.entity), Item));
                    }
                }
            }
        }
    }
    for entity in existing.into_values() {
        commands.entity(entity).despawn();
    }
    catalog.loaded = event.snapshot.loaded;
    catalog.root.clone_from(&event.snapshot.root);
    catalog.providers.clone_from(&event.snapshot.providers);
    catalog.categories = categories;
    catalog.error.clone_from(&event.snapshot.error);
    catalog.revision = catalog.revision.wrapping_add(1);
}

fn track(
    changes: Query<
        &ChildOf,
        (
            With<Item>,
            Or<(
                Added<Item>,
                Changed<ProviderId>,
                Changed<Id>,
                Changed<Name>,
                Changed<RegistrationOrder>,
                Changed<Version>,
                Changed<Icon>,
                Changed<Detail>,
                Changed<Status>,
                Changed<Operations>,
                Changed<ChildOf>,
                Added<Managed>,
            )>,
        ),
    >,
    mut catalogs: Query<&mut Catalog>,
) {
    let mut dirty = HashSet::new();
    for parent in &changes {
        dirty.insert(parent.parent());
    }
    for entity in dirty {
        if let Ok(mut catalog) = catalogs.get_mut(entity) {
            catalog.revision = catalog.revision.wrapping_add(1);
        }
    }
}

fn remove(trigger: On<Remove<Item>>, parents: Query<&ChildOf>, mut catalogs: Query<&mut Catalog>) {
    let Ok(parent) = parents.get(trigger.event_target()) else {
        return;
    };
    if let Ok(mut catalog) = catalogs.get_mut(parent.parent()) {
        catalog.revision = catalog.revision.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture {
        app: App,
        root: Entity,
    }

    impl Fixture {
        fn new() -> Self {
            let mut app = App::new();
            app.add_plugins(CatalogPlugin);
            let root = app.world_mut().spawn(Catalog::default()).id();
            Self { app, root }
        }

        fn snapshot(&mut self) -> ToolsSnapshot {
            let mut query = self
                .app
                .world_mut()
                .query_filtered::<ItemData, With<Item>>();
            let items: Vec<(u32, StateItem)> = query
                .iter(self.app.world())
                .filter(|row| row.parent.parent() == self.root)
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
            let catalog = self.app.world().get::<Catalog>(self.root).unwrap();
            ToolsSnapshot::from((catalog, items.as_slice()))
        }

        fn replace(&mut self, categories: Vec<Category>) -> ToolsSnapshot {
            self.app.world_mut().trigger(Received {
                entity: self.root,
                snapshot: ToolsSnapshot {
                    loaded: true,
                    categories,
                    ..Default::default()
                },
            });
            self.app.update();
            self.snapshot()
        }

        fn entity(&mut self, provider: &Provider, id: &str) -> Entity {
            for (entity, held_provider, held_id) in self
                .app
                .world_mut()
                .query_filtered::<(Entity, &ProviderId, &Id), With<Item>>()
                .iter(self.app.world())
            {
                if &held_provider.0 == provider && held_id.0 == id {
                    return entity;
                }
            }
            panic!("missing inventory item");
        }
    }

    #[test]
    fn refresh_preserves_identity_and_projects_order_status_and_removed_items() {
        let provider = Provider::new("npm");
        let other = Provider::new("brew");
        let first = StateItem {
            provider: provider.clone(),
            id: "shared".into(),
            name: "First".into(),
            icon: None,
            version: Some("1".into()),
            detail: String::new(),
            status: StateStatus::Installed,
            managed: true,
            operations: vec![OperationKind::Update],
        };
        let second = StateItem {
            id: "second".into(),
            name: "Second".into(),
            ..first.clone()
        };
        let external = StateItem {
            provider: other.clone(),
            name: "Other provider".into(),
            ..first.clone()
        };
        let mut fixture = Fixture::new();
        fixture.replace(vec![
            Category {
                provider: provider.clone(),
                items: vec![first.clone(), second.clone()],
            },
            Category {
                provider: other.clone(),
                items: vec![external],
            },
        ]);
        let original = fixture.entity(&provider, "shared");
        let removed = fixture.entity(&provider, "second");
        let independent = fixture.entity(&other, "shared");
        let mut refreshed = first;
        refreshed.name = "Updated".into();
        refreshed.version = Some("2".into());
        refreshed.status = StateStatus::Outdated;
        refreshed.managed = false;
        let reordered = fixture.replace(vec![
            Category {
                provider: provider.clone(),
                items: vec![second.clone(), refreshed.clone()],
            },
            Category {
                provider: other.clone(),
                items: Vec::new(),
            },
        ]);
        assert_eq!(
            reordered.categories[0].items,
            vec![second, refreshed.clone()]
        );
        assert_eq!(fixture.entity(&provider, "shared"), original);
        assert_eq!(fixture.entity(&provider, "second"), removed);
        let snapshot = fixture.replace(vec![
            Category {
                provider: provider.clone(),
                items: vec![refreshed.clone()],
            },
            Category {
                provider: other.clone(),
                items: Vec::new(),
            },
        ]);
        assert_eq!(fixture.entity(&provider, "shared"), original);
        assert!(fixture.app.world().get_entity(removed).is_err());
        assert!(fixture.app.world().get_entity(independent).is_err());
        assert_eq!(snapshot.categories[0].items, vec![refreshed]);
        assert!(snapshot.categories[1].items.is_empty());
        assert_eq!(snapshot.installed, 1);
        assert_eq!(snapshot.updates, 1);
        assert_eq!(snapshot.conflicts, 0);
        fixture
            .app
            .world_mut()
            .entity_mut(original)
            .insert(Status(StateStatus::Conflict));
        fixture.app.update();
        let updated = fixture.snapshot();
        assert_eq!(updated.installed, 0);
        assert_eq!(updated.conflicts, 1);
        fixture.app.world_mut().entity_mut(fixture.root).despawn();
        assert!(fixture.app.world().get_entity(original).is_err());
    }
}

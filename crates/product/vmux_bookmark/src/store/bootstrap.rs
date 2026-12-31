use super::ranking::{BookmarkRankingPlugin, OrderLegacy};
use super::{
    BookmarkDefaults, BookmarkFilter, BookmarkStore, OfferedBookmarkDefaults, SeedBookmarkDefaults,
};
use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use std::collections::{HashMap, HashSet};
use vmux_api::bookmark::{BookmarkFolderSettings, SmartBookmarkFolder};
use vmux_api::{BuiltinIcon, CanonicalRoute, PageIcon, VmuxRoute};
use vmux_contract::{BookmarkOrder, Folder, Pin};
use vmux_ecs::{PageMetadata, Uuid};
use vmux_store::{AutoSave, State};

pub(super) struct BookmarkBootstrapPlugin;

impl Plugin for BookmarkBootstrapPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(BookmarkRankingPlugin)
            .add_observer(insert_defaults)
            .add_observer(migrate_vm)
            .add_observer(retire_defaults)
            .add_observer(claim_pins)
            .add_observer(publish_pins)
            .add_observer(seed_folders)
            .add_observer(finish_defaults);
    }
}

const RETIRED_DEFAULT_BOOKMARKS: [&str; 2] = ["vmux://spaces/", "vmux://team/"];
pub(super) const PIN_ORDER_REVISION: u32 = 5;
pub(super) const LEGACY_PIN_ORDER_REVISION: u32 = 4;

#[derive(Clone, Copy)]
pub(super) struct BookmarkUrlKey<'a>(pub(super) &'a str);

impl From<BookmarkUrlKey<'_>> for String {
    fn from(BookmarkUrlKey(url): BookmarkUrlKey<'_>) -> Self {
        if let Some(canonical) = VmuxRoute::try_from(url)
            .ok()
            .map(|route| VmuxRoute::from(CanonicalRoute(&route)).to_string())
        {
            return canonical.trim_end_matches('/').to_ascii_lowercase();
        }
        url.trim().trim_end_matches('/').to_ascii_lowercase()
    }
}

#[derive(Component)]
pub(super) struct Seeding {
    pub(super) urls: Vec<String>,
    pub(super) folders: Vec<BookmarkFolderSettings>,
    pub(super) pin_revision: u32,
    pub(super) changed: bool,
}

#[derive(Component)]
struct NextOrder(u32);

#[derive(Component)]
pub(super) struct ClaimedPin(pub(super) Entity);

#[derive(EntityEvent)]
struct MigrateVm {
    #[event_target]
    entity: Entity,
}

#[derive(EntityEvent)]
struct RetireDefaults {
    #[event_target]
    entity: Entity,
}

#[derive(EntityEvent)]
struct ClaimPins {
    #[event_target]
    entity: Entity,
}

#[derive(EntityEvent)]
pub(super) struct PublishPins {
    #[event_target]
    pub(super) entity: Entity,
}

#[derive(EntityEvent)]
struct SeedFolders {
    #[event_target]
    entity: Entity,
}

#[derive(EntityEvent)]
struct FinishDefaults {
    #[event_target]
    entity: Entity,
}

fn insert_defaults(
    _trigger: On<SeedBookmarkDefaults>,
    If(settings): If<Single<&BookmarkDefaults>>,
    running: Query<(), With<Seeding>>,
    orders: Query<&BookmarkOrder, BookmarkFilter>,
    offered: Single<&OfferedBookmarkDefaults>,
    auto: Single<Entity, With<AutoSave<BookmarkStore>>>,
    mut commands: Commands,
) {
    let entity = *auto;
    if running.contains(entity) {
        return;
    }
    let next = orders
        .iter()
        .map(|order| order.0)
        .max()
        .map_or(0, |order| order.saturating_add(1));
    commands.entity(entity).insert((
        Seeding {
            urls: settings.urls.clone(),
            folders: settings.folders.clone(),
            pin_revision: offered.pin_order_revision,
            changed: false,
        },
        NextOrder(next),
    ));
    commands.trigger(MigrateVm { entity });
}

fn migrate_vm(
    trigger: On<MigrateVm>,
    mut roots: Query<&mut Seeding>,
    pins: Query<(Entity, &PageMetadata), With<Pin>>,
    mut offered: Single<&mut OfferedBookmarkDefaults>,
    mut commands: Commands,
) {
    let entity = trigger.event().entity;
    let Ok(mut state) = roots.get_mut(entity) else {
        return;
    };
    let vm = String::from(BookmarkUrlKey("vmux://vm/"));
    if offered.vm_root_revision == 0
        && state
            .urls
            .iter()
            .any(|url| String::from(BookmarkUrlKey(url.as_str())) == vm)
    {
        let existing = pins
            .iter()
            .any(|(_, metadata)| String::from(BookmarkUrlKey(metadata.url.as_str())) == vm);
        if !existing {
            let containers = String::from(BookmarkUrlKey("vmux://vm/docker/containers"));
            for url in &mut offered.urls {
                if String::from(BookmarkUrlKey(url.as_str())) == containers {
                    *url = "vmux://vm/".into();
                }
            }
            for (entity, metadata) in &pins {
                if String::from(BookmarkUrlKey(metadata.url.as_str())) != containers {
                    continue;
                }
                let mut metadata = metadata.clone();
                metadata.url = "vmux://vm/".into();
                metadata.title = "VM".into();
                metadata.icon = PageIcon::Builtin(BuiltinIcon::Computer);
                commands.entity(entity).insert(metadata);
            }
        }
        offered.vm_root_revision = 1;
        state.changed = true;
    }
    commands.trigger(RetireDefaults { entity });
}

fn retire_defaults(
    trigger: On<RetireDefaults>,
    mut roots: Query<&mut Seeding>,
    pins: Query<(Entity, &PageMetadata), With<Pin>>,
    mut offered: Single<&mut OfferedBookmarkDefaults>,
    mut commands: Commands,
) {
    let entity = trigger.event().entity;
    let Ok(mut state) = roots.get_mut(entity) else {
        return;
    };
    if state.pin_revision < LEGACY_PIN_ORDER_REVISION {
        let mut retired = HashSet::new();
        for url in RETIRED_DEFAULT_BOOKMARKS {
            retired.insert(String::from(BookmarkUrlKey(url)));
        }
        let mut offered_keys = HashSet::new();
        for url in &offered.urls {
            offered_keys.insert(String::from(BookmarkUrlKey(url.as_str())));
        }
        for (pin, metadata) in &pins {
            let key = String::from(BookmarkUrlKey(metadata.url.as_str()));
            if retired.contains(&key) && offered_keys.contains(&key) {
                commands.entity(pin).despawn();
                state.changed = true;
            }
        }
        offered
            .urls
            .retain(|url| !retired.contains(&String::from(BookmarkUrlKey(url.as_str()))));
    }
    commands.trigger(ClaimPins { entity });
}

fn claim_pins(
    trigger: On<ClaimPins>,
    mut roots: Query<(&mut Seeding, &NextOrder)>,
    pins: Query<&PageMetadata, With<Pin>>,
    mut offered: Single<&mut OfferedBookmarkDefaults>,
    mut commands: Commands,
) {
    let entity = trigger.event().entity;
    let Ok((mut state, next)) = roots.get_mut(entity) else {
        return;
    };
    let mut offered_keys = HashSet::new();
    for url in &offered.urls {
        offered_keys.insert(String::from(BookmarkUrlKey(url.as_str())));
    }
    let mut pinned = HashSet::new();
    for metadata in &pins {
        pinned.insert(String::from(BookmarkUrlKey(metadata.url.as_str())));
    }
    let mut order = next.0;
    let mut changed = false;
    for url in &state.urls {
        let key = String::from(BookmarkUrlKey(url.as_str()));
        if key.is_empty() || !offered_keys.insert(key.clone()) {
            continue;
        }
        offered.urls.push(url.clone());
        changed = true;
        if !pinned.insert(key) {
            continue;
        }
        commands.spawn((
            ClaimedPin(entity),
            Uuid(uuid::Uuid::new_v4().to_string()),
            PageMetadata {
                title: url.clone(),
                url: url.clone(),
                icon: PageIcon::None,
                bg_color: None,
            },
            BookmarkOrder(order),
        ));
        order = order.saturating_add(1);
    }
    state.changed |= changed;
    commands.trigger(OrderLegacy { entity });
}

fn publish_pins(
    trigger: On<PublishPins>,
    mut roots: Query<(&Seeding, &mut NextOrder)>,
    claims: Query<(Entity, &PageMetadata, &BookmarkOrder, &ClaimedPin)>,
    mut commands: Commands,
) {
    let entity = trigger.event().entity;
    let Ok((state, mut next)) = roots.get_mut(entity) else {
        return;
    };
    let mut claimed = HashMap::new();
    for (pin, metadata, order, claim) in &claims {
        if claim.0 == entity {
            claimed.insert(
                String::from(BookmarkUrlKey(metadata.url.as_str())),
                (pin, order.0),
            );
        }
    }
    let mut seen = HashSet::new();
    for url in &state.urls {
        let key = String::from(BookmarkUrlKey(url.as_str()));
        if !seen.insert(key.clone()) {
            continue;
        }
        let Some((pin, order)) = claimed.get(&key) else {
            continue;
        };
        commands.entity(*pin).remove::<ClaimedPin>().insert(Pin);
        if *order == next.0 {
            next.0 = next.0.saturating_add(1);
        }
    }
    commands.trigger(SeedFolders { entity });
}

fn seed_folders(
    trigger: On<SeedFolders>,
    mut roots: Query<(&mut Seeding, &mut NextOrder)>,
    folders: Query<(Entity, &Name, Option<&SmartBookmarkFolder>), With<Folder>>,
    orders: Query<&BookmarkOrder, BookmarkFilter>,
    mut offered: Single<&mut OfferedBookmarkDefaults>,
    mut commands: Commands,
) {
    let entity = trigger.event().entity;
    let Ok((mut state, mut next)) = roots.get_mut(entity) else {
        return;
    };
    let mut offered_keys = HashSet::new();
    for name in &offered.folders {
        offered_keys.insert(String::from(BookmarkUrlKey(name.as_str())));
    }
    let mut existing = HashMap::new();
    for (folder, name, smart) in &folders {
        existing.insert(
            String::from(BookmarkUrlKey(name.as_str())),
            (folder, smart.copied()),
        );
    }
    let mut changed = !offered.folder_bookmarks.is_empty();
    for order in &orders {
        next.0 = next.0.max(order.0.saturating_add(1));
    }
    offered.folder_bookmarks.clear();
    for setting in &state.folders {
        let key = String::from(BookmarkUrlKey(setting.name.as_str()));
        if key.is_empty() || !offered_keys.insert(key.clone()) {
            continue;
        }
        offered.folders.push(setting.name.clone());
        changed = true;
        if existing.contains_key(&key) {
            continue;
        }
        let mut folder = commands.spawn((
            Folder,
            Uuid(uuid::Uuid::new_v4().to_string()),
            Name::new(setting.name.clone()),
            BookmarkOrder(next.0),
        ));
        if let Some(smart) = setting.smart {
            folder.insert(smart);
        }
        existing.insert(key, (folder.id(), setting.smart));
        next.0 = next.0.saturating_add(1);
    }
    for setting in &state.folders {
        let Some(smart) = setting.smart else {
            continue;
        };
        let Some((folder, current)) =
            existing.get(&String::from(BookmarkUrlKey(setting.name.as_str())))
        else {
            continue;
        };
        if *current != Some(smart) {
            commands.entity(*folder).insert(smart);
            changed = true;
        }
    }
    state.changed |= changed;
    commands.trigger(FinishDefaults { entity });
}

fn finish_defaults(
    trigger: On<FinishDefaults>,
    roots: Query<&Seeding>,
    mut auto: Single<&mut State, With<AutoSave<BookmarkStore>>>,
    mut commands: Commands,
) {
    let entity = trigger.event().entity;
    let Ok(state) = roots.get(entity) else {
        return;
    };
    if state.changed {
        let revision = auto
            .loaded
            .unwrap_or_default()
            .max(auto.dirty.unwrap_or_default())
            .max(auto.saving.unwrap_or_default());
        auto.dirty = Some(revision.saturating_add(1));
    }
    commands.entity(entity).remove::<(Seeding, NextOrder)>();
}

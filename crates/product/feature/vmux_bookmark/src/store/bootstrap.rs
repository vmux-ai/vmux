use super::ranking::{BookmarkRankingPlugin, OrderLegacy};
use super::{
    BookmarkDefaults, BookmarkFilter, BookmarkStore, OfferedBookmarkDefaults, SeedBookmarkDefaults,
};
use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use std::collections::{HashMap, HashSet};
use vmux_api::PageIcon;
use vmux_api::bookmark::{BookmarkFolderSettings, SmartBookmarkFolder};
use vmux_ecs::store::{AutoSave, State};
use vmux_ecs::{BookmarkOrder, Folder, PageMetadata, Pin, Uuid};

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

impl BookmarkSeed<'_, '_> {
    const RETIRED_DEFAULT_BOOKMARKS: [&'static str; 2] = ["vmux://spaces/", "vmux://team/"];
    pub(super) const PIN_ORDER_REVISION: u32 = 5;
    pub(super) const LEGACY_PIN_ORDER_REVISION: u32 = 4;

    pub(super) fn key(url: &str) -> String {
        if let Some(canonical) = vmux_api::VmuxRoute::canonical(url) {
            return canonical.trim_end_matches('/').to_ascii_lowercase();
        }
        url.trim().trim_end_matches('/').to_ascii_lowercase()
    }
}

#[derive(SystemParam)]
pub(super) struct BookmarkSeed<'w, 's> {
    pub(super) pins:
        Query<'w, 's, (Entity, &'static PageMetadata, &'static BookmarkOrder), With<Pin>>,
    pub(super) folders:
        Query<'w, 's, (Entity, &'static Name, Option<&'static SmartBookmarkFolder>), With<Folder>>,
    pub(super) orders: Query<'w, 's, &'static BookmarkOrder, BookmarkFilter>,
    pub(super) offered: Single<'w, 's, &'static mut OfferedBookmarkDefaults>,
    pub(super) auto: Single<'w, 's, (Entity, &'static mut State), With<AutoSave<BookmarkStore>>>,
    pub(super) commands: Commands<'w, 's>,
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
    settings: Query<&BookmarkDefaults>,
    running: Query<(), With<Seeding>>,
    mut seed: BookmarkSeed,
) {
    let Ok(settings) = settings.single() else {
        return;
    };
    let entity = seed.auto.0;
    if running.contains(entity) {
        return;
    }
    let next = seed
        .orders
        .iter()
        .map(|order| order.0)
        .max()
        .map_or(0, |order| order.saturating_add(1));
    seed.commands.entity(entity).insert((
        Seeding {
            urls: settings.urls.clone(),
            folders: settings.folders.clone(),
            pin_revision: seed.offered.pin_order_revision,
            changed: false,
        },
        NextOrder(next),
    ));
    seed.commands.trigger(MigrateVm { entity });
}

fn migrate_vm(trigger: On<MigrateVm>, mut roots: Query<&mut Seeding>, mut seed: BookmarkSeed) {
    let entity = trigger.event().entity;
    let Ok(mut state) = roots.get_mut(entity) else {
        return;
    };
    let vm = BookmarkSeed::key("vmux://vm/");
    if seed.offered.vm_root_revision == 0
        && state.urls.iter().any(|url| BookmarkSeed::key(url) == vm)
    {
        let existing = seed
            .pins
            .iter()
            .any(|(_, metadata, _)| BookmarkSeed::key(&metadata.url) == vm);
        if !existing {
            let containers = BookmarkSeed::key("vmux://vm/docker/containers");
            for url in &mut seed.offered.urls {
                if BookmarkSeed::key(url) == containers {
                    *url = "vmux://vm/".into();
                }
            }
            for (entity, metadata, _) in &seed.pins {
                if BookmarkSeed::key(&metadata.url) != containers {
                    continue;
                }
                let mut metadata = metadata.clone();
                metadata.url = "vmux://vm/".into();
                metadata.title = "VM".into();
                metadata.icon = PageIcon::Builtin(vmux_api::BuiltinIcon::Computer);
                seed.commands.entity(entity).insert(metadata);
            }
        }
        seed.offered.vm_root_revision = 1;
        state.changed = true;
    }
    seed.commands.trigger(RetireDefaults { entity });
}

fn retire_defaults(
    trigger: On<RetireDefaults>,
    mut roots: Query<&mut Seeding>,
    mut seed: BookmarkSeed,
) {
    let entity = trigger.event().entity;
    let Ok(mut state) = roots.get_mut(entity) else {
        return;
    };
    if state.pin_revision < BookmarkSeed::LEGACY_PIN_ORDER_REVISION {
        let mut retired = HashSet::new();
        for url in BookmarkSeed::RETIRED_DEFAULT_BOOKMARKS {
            retired.insert(BookmarkSeed::key(url));
        }
        let mut offered = HashSet::new();
        for url in &seed.offered.urls {
            offered.insert(BookmarkSeed::key(url));
        }
        for (pin, metadata, _) in &seed.pins {
            let key = BookmarkSeed::key(&metadata.url);
            if retired.contains(&key) && offered.contains(&key) {
                seed.commands.entity(pin).despawn();
                state.changed = true;
            }
        }
        seed.offered
            .urls
            .retain(|url| !retired.contains(&BookmarkSeed::key(url)));
    }
    seed.commands.trigger(ClaimPins { entity });
}

fn claim_pins(
    trigger: On<ClaimPins>,
    mut roots: Query<(&mut Seeding, &NextOrder)>,
    mut seed: BookmarkSeed,
) {
    let entity = trigger.event().entity;
    let Ok((mut state, next)) = roots.get_mut(entity) else {
        return;
    };
    let mut offered = HashSet::new();
    for url in &seed.offered.urls {
        offered.insert(BookmarkSeed::key(url));
    }
    let mut pinned = HashSet::new();
    for (_, metadata, _) in &seed.pins {
        pinned.insert(BookmarkSeed::key(&metadata.url));
    }
    let mut order = next.0;
    let mut changed = false;
    for url in &state.urls {
        let key = BookmarkSeed::key(url);
        if key.is_empty() || !offered.insert(key.clone()) {
            continue;
        }
        seed.offered.urls.push(url.clone());
        changed = true;
        if !pinned.insert(key) {
            continue;
        }
        seed.commands.spawn((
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
    seed.commands.trigger(OrderLegacy { entity });
}

fn publish_pins(
    trigger: On<PublishPins>,
    mut roots: Query<(&Seeding, &mut NextOrder)>,
    claims: Query<(Entity, &PageMetadata, &BookmarkOrder, &ClaimedPin)>,
    mut seed: BookmarkSeed,
) {
    let entity = trigger.event().entity;
    let Ok((state, mut next)) = roots.get_mut(entity) else {
        return;
    };
    let mut claimed = HashMap::new();
    for (pin, metadata, order, claim) in &claims {
        if claim.0 == entity {
            claimed.insert(BookmarkSeed::key(&metadata.url), (pin, order.0));
        }
    }
    let mut seen = HashSet::new();
    for url in &state.urls {
        let key = BookmarkSeed::key(url);
        if !seen.insert(key.clone()) {
            continue;
        }
        let Some((pin, order)) = claimed.get(&key) else {
            continue;
        };
        seed.commands
            .entity(*pin)
            .remove::<ClaimedPin>()
            .insert(Pin);
        if *order == next.0 {
            next.0 = next.0.saturating_add(1);
        }
    }
    seed.commands.trigger(SeedFolders { entity });
}

fn seed_folders(
    trigger: On<SeedFolders>,
    mut roots: Query<(&mut Seeding, &mut NextOrder)>,
    mut seed: BookmarkSeed,
) {
    let entity = trigger.event().entity;
    let Ok((mut state, mut next)) = roots.get_mut(entity) else {
        return;
    };
    let mut offered = HashSet::new();
    for name in &seed.offered.folders {
        offered.insert(BookmarkSeed::key(name));
    }
    let mut existing = HashMap::new();
    for (folder, name, smart) in &seed.folders {
        existing.insert(BookmarkSeed::key(name.as_str()), (folder, smart.copied()));
    }
    let mut changed = !seed.offered.folder_bookmarks.is_empty();
    for order in &seed.orders {
        next.0 = next.0.max(order.0.saturating_add(1));
    }
    seed.offered.folder_bookmarks.clear();
    for setting in &state.folders {
        let key = BookmarkSeed::key(&setting.name);
        if key.is_empty() || !offered.insert(key.clone()) {
            continue;
        }
        seed.offered.folders.push(setting.name.clone());
        changed = true;
        if existing.contains_key(&key) {
            continue;
        }
        let mut folder = seed.commands.spawn((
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
        let Some((folder, current)) = existing.get(&BookmarkSeed::key(&setting.name)) else {
            continue;
        };
        if *current != Some(smart) {
            seed.commands.entity(*folder).insert(smart);
            changed = true;
        }
    }
    state.changed |= changed;
    seed.commands.trigger(FinishDefaults { entity });
}

fn finish_defaults(trigger: On<FinishDefaults>, roots: Query<&Seeding>, mut seed: BookmarkSeed) {
    let entity = trigger.event().entity;
    let Ok(state) = roots.get(entity) else {
        return;
    };
    if state.changed {
        let store_state = &mut seed.auto.1;
        let revision = store_state
            .loaded
            .unwrap_or_default()
            .max(store_state.dirty.unwrap_or_default())
            .max(store_state.saving.unwrap_or_default());
        store_state.dirty = Some(revision.saturating_add(1));
    }
    seed.commands
        .entity(entity)
        .remove::<(Seeding, NextOrder)>();
}

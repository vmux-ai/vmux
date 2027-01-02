use std::collections::{BTreeMap, HashSet};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use vmux_contract::layout::space::{
    EffectiveStartupDir, Space, SpaceBundle, SpaceId, SpaceProfile as Profile,
};
use vmux_contract::layout::tab::Tab;
use vmux_contract::layout::window::{Main, WindowHierarchy};
use vmux_contract::layout::{TabLayoutSpawnContent, TabLayoutSpawnRequest};
use vmux_contract::store::WorkspaceRestore;
use vmux_ecs::LastActivatedAt;
use vmux_ecs::page::{PageManifest, StartupPage};
use vmux_ecs::{Active, Order};
use vmux_manifest::settings::{SettingsDocument, SettingsReloaded, SettingsSaveRequest};
use vmux_profile::ActiveProfileQuery;

use crate::settings::{GlobalStartupUrl, SpaceConfig, SpaceKey, StartupDir};

pub(super) struct SpaceSyncPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum SyncPhase {
    Upsert,
    Prune,
    Publish,
}

impl Plugin for SpaceSyncPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn)
            .add_observer(activate_synced)
            .add_observer(spawn_synced_startup_tab)
            .configure_sets(
                Update,
                (SyncPhase::Upsert, SyncPhase::Prune, SyncPhase::Publish).chain(),
            )
            .add_systems(
                Update,
                (
                    upsert.in_set(SyncPhase::Upsert),
                    ApplyDeferred
                        .after(SyncPhase::Upsert)
                        .before(SyncPhase::Prune),
                    prune.in_set(SyncPhase::Prune),
                    ApplyDeferred
                        .after(SyncPhase::Prune)
                        .before(SyncPhase::Publish),
                    publish.in_set(SyncPhase::Publish),
                ),
            );
    }
}

#[derive(Component, Default)]
struct SettingsSyncState {
    initialized: bool,
    known_ids: HashSet<String>,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct ReconcileBatch {
    main: Entity,
    desired_active: Option<(String, Entity)>,
    next_known_ids: HashSet<String>,
}

#[derive(Event)]
struct ActivateSyncedSpace {
    space_id: String,
    target: Entity,
    main: Entity,
}

#[derive(Event)]
struct SpawnSyncedStartupTab {
    space_id: String,
    space: Entity,
    window: Entity,
}

type PublishedSpaceRow = (String, String, u32, String, bool);

fn spawn(mut commands: Commands) {
    commands.spawn((
        Name::new("Space settings sync"),
        SettingsSyncState::default(),
    ));
}

fn activate_synced(
    trigger: On<ActivateSyncedSpace>,
    spaces: Query<(Entity, Has<Active>, Option<&ChildOf>), With<Space>>,
    tabs: Query<&ChildOf, With<Tab>>,
    hierarchy: WindowHierarchy,
    mut commands: Commands,
) {
    let event = trigger.event();
    if spaces.get(event.target).is_ok_and(|(_, active, _)| active) {
        return;
    }
    for (entity, active, parent) in &spaces {
        if active && entity != event.target && parent.is_none_or(|p| p.parent() == event.main) {
            commands.entity(entity).remove::<Active>();
        }
    }
    commands
        .entity(event.target)
        .insert((Active, LastActivatedAt(vmux_ecs::UnixMillis::now().0)));
    if !tabs.iter().any(|parent| parent.parent() == event.target)
        && let Some(window) = hierarchy.get(event.main)
    {
        commands.trigger(SpawnSyncedStartupTab {
            space_id: event.space_id.clone(),
            space: event.target,
            window,
        });
    }
}

fn spawn_synced_startup_tab(
    trigger: On<SpawnSyncedStartupTab>,
    config: Query<&SpaceConfig>,
    settings_document: Query<&SettingsDocument>,
    global_url: Query<&GlobalStartupUrl>,
    startup_pages: Query<&PageManifest, With<StartupPage>>,
    mut layout_requests: MessageWriter<TabLayoutSpawnRequest>,
) {
    let event = trigger.event();
    let empty = BTreeMap::new();
    let spaces = config.iter().next().map_or(&empty, |c| &c.spaces);
    let global_dir = settings_document
        .iter()
        .next()
        .and_then(|doc| doc.values.get("terminal"))
        .and_then(|terminal| terminal.get("startup_dir"))
        .and_then(serde_json::Value::as_str);
    let global_url_str = global_url.iter().next().map_or("", |u| u.0.as_str());
    let fallback = startup_pages.single().ok().map_or("", |page| page.url);
    let url = GlobalStartupUrl::from((
        &SpaceKey(event.space_id.clone()),
        spaces,
        global_url_str,
        fallback,
    ))
    .0;
    let content = if url.is_empty() {
        TabLayoutSpawnContent::default()
    } else {
        TabLayoutSpawnContent::from((url, None))
    };
    layout_requests.write(TabLayoutSpawnRequest {
        space: event.space,
        primary_window: event.window,
        name: None,
        startup_dir: StartupDir::try_from((spaces, global_dir, &event.space_id, None))
            .ok()
            .map(|dir| dir.path),
        content,
        clear_pending_stack: true,
        focus: true,
        retire_tab: None,
    });
}

fn upsert(
    config: Query<&SpaceConfig>,
    settings_document: Query<&SettingsDocument>,
    profiles: Query<ActiveProfileQuery>,
    world_state: Query<(Entity, Has<Main>, Option<&WorkspaceRestore>)>,
    spaces: Query<(Entity, &SpaceId, &Name, Option<&ChildOf>), With<Space>>,
    mut reloaded: Option<MessageReader<SettingsReloaded>>,
    states: Query<(Entity, &SettingsSyncState)>,
    mut commands: Commands,
) {
    let externally_reloaded = reloaded.as_mut().is_some_and(|r| r.read().count() > 0);
    let (Some(config), Ok((state_entity, state))) = (config.iter().next(), states.single()) else {
        return;
    };
    if (state.initialized && !externally_reloaded)
        || world_state
            .iter()
            .any(|(_, _, r)| r.is_some_and(|r| !r.complete))
    {
        return;
    }
    let mut mains = world_state
        .iter()
        .filter_map(|(e, is_main, _)| is_main.then_some(e));
    let (Some(main), None) = (mains.next(), mains.next()) else {
        return;
    };
    let store_restored = world_state
        .iter()
        .any(|(_, _, r)| r.is_some_and(|r| r.store_present));
    let current = profiles.single().ok();
    let (profile_label, profile_id) = current.as_ref().map_or(("Personal", "personal"), |p| {
        (p.name.as_str(), p.profile.0.id.as_str())
    });
    let global_dir = settings_document
        .iter()
        .next()
        .and_then(|d| d.values.get("terminal"))
        .and_then(|t| t.get("startup_dir"))
        .and_then(serde_json::Value::as_str);
    let mut entries: Vec<_> = config
        .spaces
        .iter()
        .filter(|(_, o)| {
            let matches = o
                .profile
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .is_none_or(|c| {
                    c.eq_ignore_ascii_case(profile_label) || c.eq_ignore_ascii_case(profile_id)
                });
            matches && (o.name.is_some() || !store_restored)
        })
        .collect();
    entries.sort_by_key(|(id, o)| (o.order.unwrap_or(u32::MAX), *id));
    let existing: Vec<(Entity, &str, &str)> = spaces
        .iter()
        .filter(|(_, _, _, p)| p.is_none_or(|p| p.parent() == main))
        .map(|(e, id, name, _)| (e, id.0.as_str(), name.as_str()))
        .collect();
    let mut next_order = existing.len() as u32;
    let mut desired_active = None;
    for (space_id, overrides) in &entries {
        let configured_name = overrides.name.as_deref().filter(|n| !n.is_empty());
        let entity = if let Some((entity, _, current_name)) = existing
            .iter()
            .find(|(_, id, _)| id.eq_ignore_ascii_case(space_id))
        {
            if let Some(name) = configured_name
                && *current_name != name
            {
                commands.entity(*entity).insert(Name::new(name.to_owned()));
            }
            *entity
        } else {
            let order = overrides.order.unwrap_or(next_order);
            next_order = next_order.max(order.saturating_add(1));
            let dir = StartupDir::try_from((&config.spaces, global_dir, space_id, None))
                .ok()
                .map(|d| d.path);
            commands
                .spawn((
                    SpaceBundle::default(),
                    SpaceId((*space_id).clone()),
                    Name::new(configured_name.unwrap_or(space_id.as_str()).to_owned()),
                    Order(order),
                    LastActivatedAt(0),
                    Profile {
                        name: profile_label.to_owned(),
                    },
                    EffectiveStartupDir(dir),
                    ChildOf(main),
                ))
                .id()
        };
        if overrides.active {
            desired_active = Some(((*space_id).clone(), entity));
        }
    }
    commands.entity(state_entity).insert(ReconcileBatch {
        main,
        desired_active,
        next_known_ids: entries
            .iter()
            .map(|(id, _)| id.to_ascii_lowercase())
            .collect(),
    });
}

fn prune(
    config: Query<&SpaceConfig>,
    spaces: Query<
        (
            Entity,
            &SpaceId,
            Option<&Order>,
            Has<Active>,
            Option<&ChildOf>,
        ),
        With<Space>,
    >,
    mut states: Query<(Entity, &mut SettingsSyncState, &ReconcileBatch)>,
    mut commands: Commands,
) {
    let (Some(config), Ok((state_entity, mut state, batch))) =
        (config.iter().next(), states.single_mut())
    else {
        return;
    };
    let settings_ids: HashSet<String> = config
        .spaces
        .keys()
        .map(|key| key.to_ascii_lowercase())
        .collect();
    let local: Vec<(Entity, String, u32, bool)> = spaces
        .iter()
        .filter(|(_, _, _, _, parent)| parent.is_none_or(|p| p.parent() == batch.main))
        .map(|(e, id, order, active, _)| (e, id.0.clone(), order.map_or(u32::MAX, |o| o.0), active))
        .collect();
    let mut despawned = HashSet::new();
    let mut active_despawned = false;
    if state.initialized {
        let mut remaining = local.len();
        for (entity, id, _, active) in &local {
            let lower = id.to_ascii_lowercase();
            if state.known_ids.contains(&lower) && !settings_ids.contains(&lower) && remaining > 1 {
                commands.entity(*entity).despawn();
                despawned.insert(*entity);
                active_despawned |= *active;
                remaining -= 1;
            }
        }
    }
    let mut desired_active = batch.desired_active.clone();
    let surviving: Vec<_> = local
        .into_iter()
        .filter(|(entity, ..)| !despawned.contains(entity))
        .collect();
    if desired_active.is_none()
        && active_despawned
        && !surviving.iter().any(|(_, _, _, active)| *active)
        && let Some((entity, id, ..)) = surviving
            .iter()
            .min_by(|l, r| l.2.cmp(&r.2).then_with(|| l.1.cmp(&r.1)))
    {
        desired_active = Some((id.clone(), *entity));
    }
    if let Some((space_id, target)) = desired_active {
        commands.trigger(ActivateSyncedSpace {
            space_id,
            target,
            main: batch.main,
        });
    }
    state.known_ids.clone_from(&batch.next_known_ids);
    state.initialized = true;
    commands.entity(state_entity).remove::<ReconcileBatch>();
}

fn publish(
    mut settings: Query<&mut SpaceConfig>,
    profiles: Query<ActiveProfileQuery>,
    restores: Query<&WorkspaceRestore>,
    mains: Query<Entity, With<Main>>,
    spaces: Query<
        (
            &SpaceId,
            &Name,
            Option<&Order>,
            &Profile,
            Has<Active>,
            Option<&ChildOf>,
        ),
        With<Space>,
    >,
    mut states: Query<&mut SettingsSyncState>,
    mut saves: Option<MessageWriter<SettingsSaveRequest>>,
) {
    let (Some(mut settings), Ok(main), Ok(mut state)) = (
        settings.iter_mut().next(),
        mains.single(),
        states.single_mut(),
    ) else {
        return;
    };
    if !state.initialized || (!restores.is_empty() && !restores.iter().all(|r| r.complete)) {
        return;
    }
    let current = profiles.single().ok();
    let (profile_label, profile_id) = match current.as_ref() {
        Some(p) => (p.name.as_str(), p.profile.0.id.as_str()),
        None => ("Personal", "personal"),
    };
    let mut rows: Vec<PublishedSpaceRow> = spaces
        .iter()
        .filter(|(_, _, _, _, _, p)| p.is_none_or(|p| p.parent() == main))
        .map(|(id, name, order, sp, active, _)| {
            let label = if sp.name.is_empty() {
                profile_label.to_owned()
            } else {
                sp.name.clone()
            };
            (
                id.0.clone(),
                name.as_str().to_owned(),
                order.map_or(u32::MAX, |o| o.0),
                label,
                active,
            )
        })
        .collect();
    rows.sort_by(|l, r| l.2.cmp(&r.2).then_with(|| l.0.cmp(&r.0)));
    if rows.is_empty() {
        return;
    }
    let matches_profile = |configured: Option<&str>| {
        configured
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .is_none_or(|c| {
                c.eq_ignore_ascii_case(profile_label) || c.eq_ignore_ascii_case(profile_id)
            })
    };
    let row_ids: HashSet<String> = rows
        .iter()
        .map(|(id, ..)| id.to_ascii_lowercase())
        .collect();
    let rows_changed = rows
        .iter()
        .enumerate()
        .any(|(index, (id, name, _, label, active))| {
            !settings
                .spaces
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(id))
                .is_some_and(|(_, entry)| {
                    entry.name.as_deref() == Some(name.as_str())
                        && entry.order == Some(index as u32)
                        && entry.profile.as_deref() == Some(label.as_str())
                        && entry.active == *active
                })
        });
    let stale_active = settings.spaces.iter().any(|(key, entry)| {
        entry.active
            && matches_profile(entry.profile.as_deref())
            && !row_ids.contains(&key.to_ascii_lowercase())
    });
    if !rows_changed && !stale_active {
        return;
    }
    for (key, entry) in &mut settings.spaces {
        if matches_profile(entry.profile.as_deref()) && !row_ids.contains(&key.to_ascii_lowercase())
        {
            entry.active = false;
        }
    }
    for (index, (id, name, _, label, active)) in rows.into_iter().enumerate() {
        let key = settings
            .spaces
            .keys()
            .find(|existing| existing.eq_ignore_ascii_case(&id))
            .cloned()
            .unwrap_or_else(|| id.clone());
        let entry = settings.spaces.entry(key).or_default();
        entry.name = Some(name);
        entry.order = Some(index as u32);
        entry.profile = Some(label);
        entry.active = active;
        state.known_ids.insert(id.to_ascii_lowercase());
    }
    if let Some(saves) = saves.as_mut() {
        saves.write(SettingsSaveRequest);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::SpaceOverrides;
    use vmux_contract::layout::space::SpaceId;
    use vmux_manifest::settings::SettingsSection;

    #[test]
    fn external_reload_removing_active_space_activates_surviving_space() {
        let mut app = App::new();
        let mut initial_settings = SpaceConfig::default();
        initial_settings.spaces.insert(
            "alpha".to_string(),
            SpaceOverrides {
                name: Some("Alpha".to_string()),
                order: Some(0),
                active: true,
                ..Default::default()
            },
        );
        initial_settings.spaces.insert(
            "beta".to_string(),
            SpaceOverrides {
                name: Some("Beta".to_string()),
                order: Some(1),
                active: false,
                ..Default::default()
            },
        );
        app.add_message::<SettingsReloaded>()
            .add_message::<SettingsSaveRequest>()
            .add_message::<TabLayoutSpawnRequest>()
            .add_plugins(SpaceSyncPlugin);
        app.world_mut().spawn(initial_settings);
        let main = app.world_mut().spawn(Main).id();
        app.update();

        let alpha_active = app
            .world_mut()
            .query_filtered::<(&SpaceId, Has<Active>), With<Space>>()
            .iter(app.world())
            .any(|(id, active)| id.0 == "alpha" && active);
        assert!(alpha_active);

        <SpaceConfig as SettingsSection>::get_mut_in(app.world_mut())
            .unwrap()
            .spaces
            .remove("alpha");
        app.world_mut().write_message(SettingsReloaded);
        app.update();

        let remaining: Vec<(String, bool)> = app
            .world_mut()
            .query_filtered::<(&SpaceId, Has<Active>, Option<&ChildOf>), With<Space>>()
            .iter(app.world())
            .filter(|(_, _, parent)| parent.is_none_or(|parent| parent.parent() == main))
            .map(|(id, active, _)| (id.0.clone(), active))
            .collect();
        assert_eq!(remaining, vec![("beta".to_string(), true)]);
    }
}

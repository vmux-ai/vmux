use std::collections::{HashMap, HashSet};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::page::StartupPageUrl;
use vmux_ecs::profile::CurrentProfile;
use vmux_ecs::store::WorkspaceRestore;
use vmux_ecs::{Active, Order};
use vmux_history::LastActivatedAt;
use vmux_layout::profile::Profile;
use vmux_layout::space::{EffectiveStartupDir, Space, SpaceId};
use vmux_layout::tab::Tab;
use vmux_layout::window::Main;
use vmux_layout::{TabLayoutSpawnContent, TabLayoutSpawnRequest};
use vmux_setting::{
    AppSettings, AppSettingsOps, SettingsReloaded, SettingsSaveRequest, SpaceOverrides,
};

use super::SpaceWindow;

pub(super) struct SpaceSyncPlugin;

impl Plugin for SpaceSyncPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn)
            .add_systems(Update, (reconcile, ApplyDeferred, publish).chain());
    }
}

#[derive(Component, Default)]
struct SettingsSyncState {
    initialized: bool,
    known_ids: HashSet<String>,
}

type ExistingSpaceQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static SpaceId,
        &'static Name,
        Option<&'static Order>,
        &'static Profile,
        Has<Active>,
        Option<&'static ChildOf>,
    ),
    With<Space>,
>;

type ExistingSpaceRow = (Entity, String, String, u32, bool);
type PublishedSpaceRow = (String, String, u32, String, bool);

#[derive(SystemParam)]
struct ProfileScope<'w, 's> {
    profile: CurrentProfile<'w, 's>,
    restores: Query<'w, 's, &'static WorkspaceRestore>,
    mains: Query<'w, 's, Entity, With<Main>>,
    spaces: ExistingSpaceQuery<'w, 's>,
}

impl ProfileScope<'_, '_> {
    fn ready_main(&self) -> Option<Entity> {
        if !self.restores.is_empty() && !self.restores.iter().all(|restore| restore.complete) {
            return None;
        }
        self.mains.single().ok()
    }

    fn identity(&self) -> (String, String) {
        let label = self.profile.label().unwrap_or("Personal").to_string();
        let id = self
            .profile
            .profile()
            .map(|current| current.id().to_string())
            .unwrap_or_else(|| "personal".to_string());
        (label, id)
    }

    fn matches(configured: Option<&str>, label: &str, id: &str) -> bool {
        let Some(configured) = configured.map(str::trim).filter(|value| !value.is_empty()) else {
            return true;
        };
        configured.eq_ignore_ascii_case(label) || configured.eq_ignore_ascii_case(id)
    }

    fn store_restored(&self) -> bool {
        self.restores.iter().any(|restore| restore.store_present)
    }

    fn existing_rows(&self, main: Entity) -> Vec<ExistingSpaceRow> {
        self.spaces
            .iter()
            .filter(|(_, _, _, _, _, _, parent)| {
                parent.is_none_or(|parent| parent.parent() == main)
            })
            .map(|(entity, id, name, order, _, active, _)| {
                (
                    entity,
                    id.0.clone(),
                    name.as_str().to_owned(),
                    order.map(|order| order.0).unwrap_or(u32::MAX),
                    active,
                )
            })
            .collect()
    }

    fn published_rows(&self, main: Entity, fallback_label: &str) -> Vec<PublishedSpaceRow> {
        let mut rows: Vec<PublishedSpaceRow> = self
            .spaces
            .iter()
            .filter(|(_, _, _, _, _, _, parent)| {
                parent.is_none_or(|parent| parent.parent() == main)
            })
            .map(|(_, id, name, order, space_profile, active, _)| {
                let label = if space_profile.name.is_empty() {
                    fallback_label.to_owned()
                } else {
                    space_profile.name.clone()
                };
                (
                    id.0.clone(),
                    name.as_str().to_owned(),
                    order.map(|o| o.0).unwrap_or(u32::MAX),
                    label,
                    active,
                )
            })
            .collect();
        rows.sort_by(|left, right| left.2.cmp(&right.2).then_with(|| left.0.cmp(&right.0)));
        rows
    }
}

#[derive(SystemParam)]
struct SpaceActivator<'w, 's> {
    space_window: SpaceWindow<'w, 's>,
    tabs: Query<'w, 's, &'static ChildOf, With<Tab>>,
    startup_page: StartupPageUrl<'w, 's>,
    layout_requests: MessageWriter<'w, TabLayoutSpawnRequest>,
}

impl SpaceActivator<'_, '_> {
    fn activate(
        &mut self,
        active_id: &str,
        target: Entity,
        existing: &[ExistingSpaceRow],
        settings: &AppSettings,
        main: Entity,
        commands: &mut Commands,
    ) {
        if existing
            .iter()
            .any(|(entity, _, _, _, active)| *entity == target && *active)
        {
            return;
        }
        for (entity, _, _, _, active) in existing {
            if *active && *entity != target {
                commands.entity(*entity).remove::<Active>();
            }
        }
        commands
            .entity(target)
            .insert((Active, LastActivatedAt::now()));
        if !self.tabs.iter().any(|parent| parent.parent() == target)
            && let Some(window) = self.space_window.window_of(main)
        {
            let startup_dir = AppSettingsOps(settings).startup_dir(active_id);
            let url = AppSettingsOps(settings)
                .startup_url(active_id, self.startup_page.get().unwrap_or_default());
            let content = if url.is_empty() {
                TabLayoutSpawnContent::startup_url_or_prompt()
            } else {
                TabLayoutSpawnContent::url(url, None)
            };
            self.layout_requests.write(TabLayoutSpawnRequest {
                space: target,
                primary_window: window,
                name: None,
                startup_dir,
                content,
                clear_pending_stack: true,
                focus: true,
                retire_tab: None,
            });
        }
    }
}

#[derive(SystemParam)]
struct ReconcileTarget<'w, 's> {
    commands: Commands<'w, 's>,
}

impl ReconcileTarget<'_, '_> {
    fn upsert(
        &mut self,
        entries: &[(&String, &SpaceOverrides)],
        existing: &[ExistingSpaceRow],
        settings: &AppSettings,
        profile_label: &str,
        main: Entity,
    ) -> (HashMap<String, Entity>, Option<(String, Entity)>) {
        let mut next_order = existing.len() as u32;
        let mut by_id: HashMap<String, Entity> = existing
            .iter()
            .map(|(entity, id, _, _, _)| (id.to_ascii_lowercase(), *entity))
            .collect();
        let mut desired_active = None;
        for (space_id, overrides) in entries {
            let entity = if let Some((entity, _, current_name, _, _)) = existing
                .iter()
                .find(|(_, id, _, _, _)| id.eq_ignore_ascii_case(space_id))
            {
                if let Some(name) = overrides.name.as_deref().filter(|n| !n.is_empty())
                    && current_name != name
                {
                    self.commands
                        .entity(*entity)
                        .insert(Name::new(name.to_owned()));
                }
                *entity
            } else {
                let display = overrides
                    .name
                    .as_deref()
                    .filter(|n| !n.is_empty())
                    .unwrap_or(space_id.as_str());
                let order = overrides.order.unwrap_or(next_order);
                next_order = next_order.max(order.saturating_add(1));
                let dir = AppSettingsOps(settings).startup_dir(space_id);
                let spawned = self
                    .commands
                    .spawn((
                        Space::bundle(),
                        SpaceId((*space_id).clone()),
                        Name::new(display.to_owned()),
                        Order(order),
                        LastActivatedAt(0),
                        Profile {
                            name: profile_label.to_owned(),
                        },
                        EffectiveStartupDir(dir),
                        ChildOf(main),
                    ))
                    .id();
                by_id.insert(space_id.to_ascii_lowercase(), spawned);
                spawned
            };
            if overrides.active {
                desired_active = Some(((*space_id).clone(), entity));
            }
        }
        (by_id, desired_active)
    }
}

fn spawn(mut commands: Commands) {
    commands.spawn((
        Name::new("Space settings sync"),
        SettingsSyncState::default(),
    ));
}

fn reconcile(
    settings: Option<Res<AppSettings>>,
    scope: ProfileScope,
    mut reloaded: Option<MessageReader<SettingsReloaded>>,
    mut states: Query<&mut SettingsSyncState>,
    mut target: ReconcileTarget,
    mut activator: SpaceActivator,
) {
    let externally_reloaded = reloaded
        .as_mut()
        .is_some_and(|reader| reader.read().count() > 0);
    let Some(settings) = settings else {
        return;
    };
    let Some(main) = scope.ready_main() else {
        return;
    };
    let Ok(mut state) = states.single_mut() else {
        return;
    };
    if state.initialized && !externally_reloaded {
        return;
    }
    let (profile_label, profile_id) = scope.identity();
    let store_restored = scope.store_restored();
    let mut entries: Vec<_> = settings
        .spaces
        .iter()
        .filter(|(_, overrides)| {
            ProfileScope::matches(overrides.profile.as_deref(), &profile_label, &profile_id)
                && (overrides.name.is_some() || !store_restored)
        })
        .collect();
    entries.sort_by(|(left_id, left), (right_id, right)| {
        left.order
            .unwrap_or(u32::MAX)
            .cmp(&right.order.unwrap_or(u32::MAX))
            .then_with(|| left_id.cmp(right_id))
    });
    let existing = scope.existing_rows(main);
    let (entities_by_id, mut desired_active) =
        target.upsert(&entries, &existing, &settings, &profile_label, main);
    let settings_ids: HashSet<String> = settings
        .spaces
        .keys()
        .map(|key| key.to_ascii_lowercase())
        .collect();
    let mut despawned = HashSet::new();
    let mut active_despawned = false;
    if state.initialized {
        let mut remaining = entities_by_id.len();
        for (entity, id, _, _, active) in &existing {
            let lower = id.to_ascii_lowercase();
            if state.known_ids.contains(&lower) && !settings_ids.contains(&lower) && remaining > 1 {
                target.commands.entity(*entity).despawn();
                despawned.insert(*entity);
                if *active {
                    active_despawned = true;
                }
                remaining -= 1;
            }
        }
    }
    let surviving: Vec<ExistingSpaceRow> = existing
        .into_iter()
        .filter(|(entity, _, _, _, _)| !despawned.contains(entity))
        .collect();
    if desired_active.is_none()
        && active_despawned
        && !surviving.iter().any(|(_, _, _, _, active)| *active)
        && let Some((fallback_entity, fallback_id, _, _, _)) = surviving
            .iter()
            .min_by(|left, right| left.3.cmp(&right.3).then_with(|| left.1.cmp(&right.1)))
    {
        desired_active = Some((fallback_id.clone(), *fallback_entity));
    }
    if let Some((active_id, active_entity)) = desired_active {
        activator.activate(
            &active_id,
            active_entity,
            &surviving,
            &settings,
            main,
            &mut target.commands,
        );
    }
    state.known_ids = entries
        .iter()
        .map(|(space_id, _)| space_id.to_ascii_lowercase())
        .collect();
    state.initialized = true;
}

fn publish(
    settings: Option<ResMut<AppSettings>>,
    scope: ProfileScope,
    mut states: Query<&mut SettingsSyncState>,
    mut saves: Option<MessageWriter<SettingsSaveRequest>>,
) {
    let Some(mut settings) = settings else {
        return;
    };
    let Some(main) = scope.ready_main() else {
        return;
    };
    let Ok(mut state) = states.single_mut() else {
        return;
    };
    if !state.initialized {
        return;
    }
    let (profile_label, profile_id) = scope.identity();
    let rows = scope.published_rows(main, &profile_label);
    if rows.is_empty() {
        return;
    }
    let mut row_ids = HashSet::new();
    let mut needs_update = false;
    for (index, (id, name, _, label, active)) in rows.iter().enumerate() {
        row_ids.insert(id.to_ascii_lowercase());
        let expected_order = index as u32;
        let matching = settings
            .spaces
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(id))
            .map(|(_, value)| value);
        let in_sync = matching.is_some_and(|entry| {
            entry.name.as_deref() == Some(name.as_str())
                && entry.order == Some(expected_order)
                && entry.profile.as_deref() == Some(label.as_str())
                && entry.active == *active
        });
        if !in_sync {
            needs_update = true;
        }
    }
    if !needs_update {
        for (key, entry) in &settings.spaces {
            if entry.active
                && ProfileScope::matches(entry.profile.as_deref(), &profile_label, &profile_id)
                && !row_ids.contains(&key.to_ascii_lowercase())
            {
                needs_update = true;
                break;
            }
        }
    }
    if !needs_update {
        return;
    }
    for (key, entry) in &mut settings.spaces {
        if ProfileScope::matches(entry.profile.as_deref(), &profile_label, &profile_id)
            && !row_ids.contains(&key.to_ascii_lowercase())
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
    use vmux_layout::space::SpaceId;

    #[test]
    fn external_reload_removing_active_space_activates_surviving_space() {
        let mut app = App::new();
        let mut initial_settings = AppSettings::default();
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
        app.insert_resource(initial_settings)
            .add_message::<SettingsReloaded>()
            .add_message::<SettingsSaveRequest>()
            .add_message::<TabLayoutSpawnRequest>()
            .add_plugins(SpaceSyncPlugin);
        let main = app.world_mut().spawn(Main).id();
        app.update();

        let alpha_active = app
            .world_mut()
            .query_filtered::<(&SpaceId, Has<Active>), With<Space>>()
            .iter(app.world())
            .any(|(id, active)| id.0 == "alpha" && active);
        assert!(alpha_active);

        app.world_mut()
            .resource_mut::<AppSettings>()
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

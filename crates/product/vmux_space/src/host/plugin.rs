use std::collections::BTreeMap;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Command;
use vmux_contract::event::{ProjectNavigation, ProjectTreeToggle};
use vmux_contract::layout::LayoutRestoreRequest;
use vmux_contract::layout::space::{
    EffectiveStartupDir, Space, SpaceBundle, SpaceId, SpaceOfflineMode, SpaceProfile as Profile,
};
use vmux_contract::layout::window::Main;
use vmux_contract::page::SpacesPageSpawnRequest;
use vmux_contract::space::SpaceWorkspaces;
use vmux_contract::store::WorkspaceRestore;
use vmux_contract::{EffectiveStartupUrl, LayoutStartupSet, WorkspaceKind};
use vmux_ecs::LastActivatedAt;
use vmux_ecs::UiIpcEventPlugin;
use vmux_ecs::page::HostedUiPlugin;
use vmux_ecs::page::{PageManifest, StartupPage};
use vmux_ecs::{
    Active, DomainSet, LayoutSet, Order, OrderPlugin, PageOpenRequest, PageOpenTarget,
    PipelinePlugin, RenamePlugin, UiStatePlugin,
};
#[cfg(test)]
use vmux_manifest::command::CommandInvocation;
use vmux_manifest::command::CommandMessagePlugin;
use vmux_manifest::settings::{SettingsDocument, SettingsSectionPlugin};
use vmux_profile::ActiveProfileQuery;

use crate::settings::{
    GlobalStartupUrl, SpaceConfig, SpaceKey, SpaceSettingsPolicyPlugin, StartupDir,
};

use super::SpaceToolPlugin;
use super::agent::SpaceAgentPlugin;
use super::composer::SpaceComposerPlugin;
use super::key::SpaceKeyPlugin;
use super::project::SpaceProjectPlugin;
use super::snapshot_updater::SnapshotPlugin;
use super::spaces::Spaces;
use super::store::WorkspaceStorePlugin;

use crate::event::{
    ProjectActivateRequest, ProjectForgetRequest, ProjectPickerRequest, SpaceAttachRequest,
    SpaceCreateRequest, SpaceDeleteRequest, SpaceFormCloseRequest, SpaceFormInputRequest,
    SpaceFormOpenRequest, SpaceFormRegenerateRequest, SpaceOfflineModeRequest,
    SpaceOpenPageRequest, SpaceRenameRequest, SpacesUiState,
};
use lifecycle::SpaceLifecyclePlugin;
pub use navigation::LastActiveSpace;
use navigation::SpaceNavigationPlugin;
use palette::SpacePalettePlugin;
pub(crate) use surface::SpaceForm;
use surface::SpaceSurfacePlugin;
use sync::SpaceSyncPlugin;

mod lifecycle;
mod navigation;
mod palette;
mod spawn;
mod surface;
mod sync;
#[cfg(test)]
mod tests;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct SpaceStartupSyncSet;

#[vmux_page::page]
pub struct SpacePlugin;

impl Plugin for SpacePlugin {
    fn build(&self, app: &mut App) {
        #[cfg(feature = "ui")]
        app.add_plugins(crate::ui::SpacesPage::plugin());
        app.add_plugins((
            RenamePlugin,
            OrderPlugin,
            PipelinePlugin,
            SpaceAgentPlugin,
            SpaceComposerPlugin,
            WorkspaceStorePlugin,
            SpacePalettePlugin,
            SpaceSurfacePlugin,
            SpaceLifecyclePlugin,
            SpaceNavigationPlugin,
            SpaceSyncPlugin,
            SettingsSectionPlugin::<SpaceConfig>::default(),
        ))
        .add_plugins((
            SpaceSettingsPolicyPlugin,
            SpaceToolPlugin,
            UiStatePlugin::<SpacesUiState>::default(),
            UiStatePlugin::<ProjectNavigation>::default(),
            HostedUiPlugin::<Spaces>::new(Self::manifest()),
            SpaceKeyPlugin,
            SpaceProjectPlugin,
            SnapshotPlugin,
            CommandMessagePlugin {
                registrations: &[
                    OpenRequest::COMMAND_MESSAGE,
                    CommandBarSpaceOpenRequest::COMMAND_MESSAGE,
                    ToggleOfflineRequest::COMMAND_MESSAGE,
                ],
            },
            UiIpcEventPlugin::<(
                SpaceAttachRequest,
                SpaceCreateRequest,
                SpaceDeleteRequest,
                SpaceOpenPageRequest,
                SpaceRenameRequest,
                SpaceOfflineModeRequest,
                SpaceFormOpenRequest,
                SpaceFormInputRequest,
                SpaceFormRegenerateRequest,
                SpaceFormCloseRequest,
            )>::default(),
            UiIpcEventPlugin::<(
                ProjectActivateRequest,
                ProjectForgetRequest,
                ProjectPickerRequest,
                ProjectTreeToggle,
            )>::default(),
        ))
        .register_type::<WorkspaceKind>()
        .add_message::<SpaceAttachRequest>()
        .add_message::<SpaceCreateRequest>()
        .add_message::<SpaceDeleteRequest>()
        .add_message::<SpaceOpenPageRequest>()
        .add_message::<SpaceRenameRequest>()
        .add_message::<SpaceOfflineModeRequest>()
        .add_message::<OpenRequest>()
        .add_message::<ToggleOfflineRequest>()
        .add_message::<CommandBarSpaceOpenRequest>()
        .add_message::<SpacesPageSpawnRequest>()
        .add_systems(
            Update,
            (
                relay_requests::<SpaceAttachRequest>,
                relay_requests::<SpaceCreateRequest>,
                relay_requests::<SpaceDeleteRequest>,
                relay_requests::<SpaceOpenPageRequest>,
                relay_requests::<SpaceRenameRequest>,
                relay_requests::<SpaceOfflineModeRequest>,
                respond_spaces_spawn.in_set(DomainSet::Domain),
            ),
        )
        .add_systems(
            Update,
            (sync_workspaces, update_effective_startup)
                .chain()
                .in_set(LayoutSet::EffectiveStartup)
                .in_set(SpaceStartupSyncSet)
                .in_set(DomainSet::Command)
                .after(LayoutSet::CurrentSpace),
        )
        .add_systems(
            Startup,
            (
                sync_workspaces,
                ensure_bootstrap,
                ApplyDeferred,
                update_effective_startup,
            )
                .chain()
                .after(LayoutStartupSet::Window)
                .after(LayoutStartupSet::Store)
                .before(LayoutStartupSet::DefaultTab),
        );
        InitSpaceState.apply(app.world_mut());
    }
}

struct InitSpaceState;

impl Command for InitSpaceState {
    type Out = ();

    fn apply(self, world: &mut World) {
        if world
            .query::<&GlobalStartupUrl>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((Name::new("Global startup URL"), GlobalStartupUrl::default()));
        }
        if world
            .query::<&SpaceWorkspaces>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((Name::new("Space workspaces"), SpaceWorkspaces::default()));
        }
    }
}

fn sync_workspaces(config: Query<Ref<SpaceConfig>>, mut workspaces_q: Query<&mut SpaceWorkspaces>) {
    let Some(config) = config.iter().next() else {
        return;
    };
    let Some(mut workspaces) = workspaces_q.iter_mut().next() else {
        return;
    };
    if !config.is_changed() && !config.is_added() {
        return;
    }
    if workspaces.spaces != config.spaces || workspaces.projects != config.projects {
        workspaces.spaces.clone_from(&config.spaces);
        workspaces.projects.clone_from(&config.projects);
    }
}

fn ensure_bootstrap(
    spaces: Query<(), With<Space>>,
    mains: Query<Entity, With<Main>>,
    restore: Query<&WorkspaceRestore>,
    settings: Query<&SpaceConfig>,
    profiles: Query<ActiveProfileQuery>,
    mut layout: MessageWriter<LayoutRestoreRequest>,
    mut commands: Commands,
) {
    if !spaces.is_empty() || restore.single().is_ok_and(|restore| restore.store_present) {
        return;
    }
    let current = profiles.single().ok();
    let profile_label = current
        .as_ref()
        .map_or("Personal", |current| current.name.as_str())
        .to_string();
    let profile_id = current
        .as_ref()
        .map(|current| current.profile.0.id.as_str())
        .unwrap_or("personal");
    let main = mains.single().ok();
    let mut initial = Vec::new();
    if let Some(settings) = settings.iter().next() {
        let mut named: Vec<_> = settings
            .spaces
            .iter()
            .filter(|(_, overrides)| {
                let has_name = overrides
                    .name
                    .as_deref()
                    .is_some_and(|name| !name.trim().is_empty());
                let matches_profile = overrides
                    .profile
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .is_none_or(|configured| {
                        configured.eq_ignore_ascii_case(&profile_label)
                            || configured.eq_ignore_ascii_case(profile_id)
                    });
                has_name && matches_profile
            })
            .collect();
        if !named.is_empty() {
            named.sort_by(|(left_id, left), (right_id, right)| {
                left.order
                    .unwrap_or(u32::MAX)
                    .cmp(&right.order.unwrap_or(u32::MAX))
                    .then_with(|| left_id.cmp(right_id))
            });
            let active_index = named
                .iter()
                .position(|(_, overrides)| overrides.active)
                .unwrap_or(0);
            for (index, (space_id, overrides)) in named.into_iter().enumerate() {
                let display = overrides
                    .name
                    .as_deref()
                    .unwrap_or(space_id.as_str())
                    .to_owned();
                initial.push((
                    SpaceId(space_id.clone()),
                    display,
                    overrides.order.unwrap_or(index as u32),
                    index == active_index,
                ));
            }
        }
    }
    if initial.is_empty() {
        initial.push((
            SpaceId(crate::model::BOOTSTRAP_SPACE_ID.into()),
            "Personal".to_owned(),
            0,
            true,
        ));
        initial.push((SpaceId("work".to_owned()), "Work".to_owned(), 1, false));
    }
    for (space_id, display, order, is_active) in initial {
        let mut space = commands.spawn((
            SpaceBundle::default(),
            space_id,
            Name::new(display),
            Order(order),
            Profile {
                name: profile_label.clone(),
            },
        ));
        if is_active {
            space.insert((Active, LastActivatedAt(vmux_ecs::UnixMillis::now().0)));
        } else {
            space.insert(LastActivatedAt(0));
        }
        if let Some(main) = main {
            space.insert(ChildOf(main));
        }
    }
    layout.write(LayoutRestoreRequest);
}

#[vmux_manifest::command::command("open_in_new_space")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct OpenRequest {
    pub url: Option<String>,
}

#[vmux_manifest::command::command("space_open")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
struct CommandBarSpaceOpenRequest;

#[vmux_manifest::command::command("space_toggle_offline")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ToggleOfflineRequest;

fn update_effective_startup(
    config: Query<Ref<SpaceConfig>>,
    settings_document: Query<Ref<SettingsDocument>>,
    global_url: Query<Ref<GlobalStartupUrl>>,
    startup_pages: Query<&PageManifest, With<StartupPage>>,
    mut spaces: Query<
        (
            Ref<SpaceId>,
            &mut EffectiveStartupUrl,
            &mut EffectiveStartupDir,
            &mut SpaceOfflineMode,
        ),
        With<Space>,
    >,
) {
    let config = config.iter().next();
    let doc = settings_document.iter().next();
    let global_startup_url = global_url.iter().next();
    let settings_changed = config.as_ref().is_some_and(|c| c.is_changed())
        || doc.as_ref().is_some_and(|d| d.is_changed())
        || global_startup_url.as_ref().is_some_and(|u| u.is_changed());
    let empty = BTreeMap::new();
    let configured_spaces = config.as_ref().map_or(&empty, |c| &c.spaces);
    let global_dir = doc
        .as_ref()
        .and_then(|doc| doc.values.get("terminal"))
        .and_then(|terminal| terminal.get("startup_dir"))
        .and_then(serde_json::Value::as_str);
    let global_url_str = global_startup_url.as_ref().map_or("", |url| url.0.as_str());
    let default_startup = startup_pages.single().ok().map_or("", |page| page.url);
    for (id, mut effective_url, mut effective_dir, mut offline_mode) in &mut spaces {
        let next_url = GlobalStartupUrl::from((
            &SpaceKey(id.0.clone()),
            configured_spaces,
            global_url_str,
            default_startup,
        ))
        .0;
        if effective_url.0 != next_url {
            effective_url.0 = next_url;
        }
        let next_offline = SpaceKey::try_from((&SpaceKey(id.0.clone()), configured_spaces))
            .ok()
            .and_then(|key| configured_spaces.get(&key.0))
            .is_some_and(|overrides| overrides.offline_only);
        if (settings_changed || id.is_changed() || offline_mode.is_added())
            && offline_mode.0 != next_offline
        {
            offline_mode.0 = next_offline;
        }
        if !settings_changed
            && !id.is_changed()
            && !effective_dir.is_added()
            && effective_dir.0.as_ref().is_none_or(|path| path.is_dir())
        {
            continue;
        }
        let next = StartupDir::try_from((configured_spaces, global_dir, &id.0, None))
            .ok()
            .map(|dir| dir.path);
        if effective_dir.0 != next {
            effective_dir.0 = next;
        }
    }
}

fn relay_requests<T: Message + Clone>(
    mut reader: PopulatedMessageReader<T>,
    mut commands: Commands,
) {
    for request in reader.read() {
        commands.trigger(vmux_ecs::UiEvent {
            page: Entity::PLACEHOLDER,
            payload: request.clone(),
        });
    }
}

#[derive(bevy_ecs::query::QueryData)]
pub(super) struct SpaceListRow {
    pub(super) entity: Entity,
    pub(super) id: &'static SpaceId,
    pub(super) name: &'static Name,
    pub(super) active: Has<Active>,
    pub(super) order: Option<&'static Order>,
    pub(super) children: Option<&'static Children>,
    pub(super) parent: &'static ChildOf,
    pub(super) offline_mode: Option<&'static SpaceOfflineMode>,
}

fn respond_spaces_spawn(
    mut reader: PopulatedMessageReader<SpacesPageSpawnRequest>,
    mut page_open: MessageWriter<PageOpenRequest>,
) {
    for req in reader.read() {
        page_open.write(PageOpenRequest {
            target: PageOpenTarget::Stack(req.target_stack),
            url: SpacePlugin::manifest().url.to_string(),
            request_id: None,
        });
    }
}

use bevy_app::prelude::*;
use bevy_cef::prelude::HostWindow;
use bevy_ecs::prelude::*;
use vmux_command::{CommandInvocation, CommandRuntimePlugin, ReadCommandRequests};
use vmux_ecs::UiIpcEventPlugin;
use vmux_ecs::event::ProjectNavigation;
use vmux_ecs::page::{SpacesPageSpawnRequest, StartupPageUrl};
use vmux_ecs::profile::CurrentProfile;
use vmux_ecs::store::WorkspaceRestore;
use vmux_ecs::{
    Active, EffectiveStartupUrl, Order, OrderPlugin, PageOpenRequest, PageOpenTarget, RenamePlugin,
    UiStatePlugin,
};
use vmux_history::LastActivatedAt;
use vmux_layout::hosted_page::HostedUiPlugin;
use vmux_layout::profile::Profile;
use vmux_layout::space::{
    CurrentSpaceSet, EffectiveStartupDir, EffectiveStartupSet, Space, SpaceId, SpaceOfflineMode,
};
use vmux_layout::window::{FocusedWindow, Main, WindowHierarchy};
use vmux_layout::{LayoutContractPlugin, LayoutRestoreRequest, LayoutStartupSet};
use vmux_setting::{AppSettings, SettingsLoadSet};

use super::SpaceToolPlugin;
use super::agent::SpaceAgentPlugin;
use super::composer::SpaceComposerPlugin;
use super::identity::SpaceIdentity;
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
use palette::SpacePalettePlugin;
pub(crate) use surface::SpaceForm;
use surface::SpaceSurfacePlugin;
use sync::SpaceSyncPlugin;

mod lifecycle;
mod palette;
mod surface;
mod sync;
#[cfg(test)]
mod tests;

#[vmux_page::page]
pub struct SpacePlugin;

impl Plugin for SpacePlugin {
    fn build(&self, app: &mut App) {
        #[cfg(ui)]
        app.add_plugins(crate::ui::SpacesPage::plugin());
        if !app.is_plugin_added::<CommandRuntimePlugin>() {
            app.add_plugins(CommandRuntimePlugin);
        }
        if !app.is_plugin_added::<RenamePlugin>() {
            app.add_plugins(RenamePlugin);
        }
        if !app.is_plugin_added::<OrderPlugin>() {
            app.add_plugins(OrderPlugin);
        }
        app.add_plugins((
            SpaceAgentPlugin,
            SpaceComposerPlugin,
            WorkspaceStorePlugin,
            SpacePalettePlugin,
            SpaceSurfacePlugin,
            SpaceLifecyclePlugin,
            SpaceSyncPlugin,
        ))
        .add_plugins(SpaceToolPlugin)
        .add_plugins(LayoutContractPlugin)
        .add_plugins(UiStatePlugin::<SpacesUiState>::default())
        .add_plugins(UiStatePlugin::<ProjectNavigation>::default())
        .add_message::<SpaceAttachRequest>()
        .add_message::<SpaceCreateRequest>()
        .add_message::<SpaceDeleteRequest>()
        .add_message::<SpaceOpenPageRequest>()
        .add_message::<SpaceRenameRequest>()
        .add_message::<SpaceOfflineModeRequest>()
        .add_message::<OpenRequest>()
        .add_message::<ToggleOfflineRequest>()
        .add_message::<CommandBarSpaceOpenRequest>()
        .add_systems(
            Update,
            (
                relay_requests::<SpaceAttachRequest>,
                relay_requests::<SpaceCreateRequest>,
                relay_requests::<SpaceDeleteRequest>,
                relay_requests::<SpaceOpenPageRequest>,
                relay_requests::<SpaceRenameRequest>,
                relay_requests::<SpaceOfflineModeRequest>,
            ),
        )
        .add_systems(
            Update,
            update_effective_startup
                .in_set(EffectiveStartupSet)
                .after(CurrentSpaceSet)
                .before(ReadCommandRequests),
        )
        .add_systems(
            Startup,
            (ensure_bootstrap, ApplyDeferred, update_effective_startup)
                .chain()
                .after(SettingsLoadSet)
                .after(LayoutStartupSet::Window)
                .after(LayoutStartupSet::Store)
                .before(LayoutStartupSet::DefaultTab),
        )
        .add_message::<SpacesPageSpawnRequest>()
        .add_systems(Update, respond_spaces_spawn.in_set(ReadCommandRequests))
        .add_plugins((
            HostedUiPlugin::<Spaces>::new(Self::manifest()),
            SpaceKeyPlugin,
            SpaceProjectPlugin,
            SnapshotPlugin,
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
                vmux_ecs::event::ProjectTreeToggle,
            )>::default(),
        ));
    }
}

#[allow(clippy::too_many_arguments)]
fn ensure_bootstrap(
    spaces: Query<(), With<Space>>,
    mains: Query<Entity, With<Main>>,
    restore: Query<&WorkspaceRestore>,
    settings: Option<Res<AppSettings>>,
    profile: CurrentProfile,
    mut layout: MessageWriter<LayoutRestoreRequest>,
    mut commands: Commands,
) {
    if !spaces.is_empty() || restore.single().is_ok_and(|restore| restore.store_present) {
        return;
    }
    let profile_label = profile.label().unwrap_or("Personal").to_string();
    let profile_id = profile
        .profile()
        .map(|current| current.id())
        .unwrap_or("personal");
    let main = mains.single().ok();
    let mut initial = Vec::new();
    if let Some(settings) = settings.as_deref() {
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
            SpaceIdentity::bootstrap_id(),
            "Personal".to_owned(),
            0,
            true,
        ));
        initial.push((SpaceId("work".to_owned()), "Work".to_owned(), 1, false));
    }
    for (space_id, display, order, is_active) in initial {
        let mut space = commands.spawn((
            Space::bundle(),
            space_id,
            Name::new(display),
            Order(order),
            Profile {
                name: profile_label.clone(),
            },
        ));
        if is_active {
            space.insert((Active, LastActivatedAt::now()));
        } else {
            space.insert(LastActivatedAt(0));
        }
        if let Some(main) = main {
            space.insert(ChildOf(main));
        }
    }
    layout.write(LayoutRestoreRequest);
}

#[vmux_command::command(message)]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct OpenRequest {
    pub url: Option<String>,
}

#[vmux_command::command(message)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
struct CommandBarSpaceOpenRequest;

#[vmux_command::command(message)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ToggleOfflineRequest;

impl TryFrom<&CommandInvocation> for ToggleOfflineRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        (invocation.id == "space_toggle_offline")
            .then_some(Self)
            .ok_or(())
    }
}

impl TryFrom<&CommandInvocation> for CommandBarSpaceOpenRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        (invocation.id == "space_open").then_some(Self).ok_or(())
    }
}

impl TryFrom<&CommandInvocation> for OpenRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        (invocation.id == "open_in_new_space")
            .then(|| Self {
                url: vmux_command::CommandArguments(invocation).get("url"),
            })
            .ok_or(())
    }
}

fn update_effective_startup(
    settings: Option<Res<AppSettings>>,
    startup_page: StartupPageUrl,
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
    let settings_changed = settings
        .as_ref()
        .is_some_and(|settings| settings.is_changed());
    for (id, mut effective_url, mut effective_dir, mut offline_mode) in &mut spaces {
        let next_url = settings
            .as_deref()
            .map(|settings| {
                vmux_setting::AppSettingsOps(settings)
                    .startup_url(&id.0, startup_page.get().unwrap_or_default())
            })
            .unwrap_or_else(|| startup_page.get().unwrap_or_default().to_string());
        if effective_url.0 != next_url {
            effective_url.0 = next_url;
        }
        let next_offline = settings
            .as_deref()
            .and_then(|settings| vmux_setting::AppSettingsOps(settings).space(&id.0))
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
        let next = settings
            .as_deref()
            .and_then(|settings| vmux_setting::AppSettingsOps(settings).startup_dir(&id.0));
        if effective_dir.0 != next {
            effective_dir.0 = next;
        }
    }
}

fn relay_requests<T: Message + Clone>(mut reader: MessageReader<T>, mut commands: Commands) {
    for request in reader.read() {
        commands.trigger(vmux_ecs::UiEvent {
            page: Entity::PLACEHOLDER,
            payload: request.clone(),
        });
    }
}

type SpaceListQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static SpaceId,
        &'static Name,
        Has<Active>,
        Option<&'static Order>,
        Option<&'static Children>,
        &'static ChildOf,
        Option<&'static SpaceOfflineMode>,
    ),
    With<Space>,
>;

#[derive(bevy_ecs::system::SystemParam)]
struct SpaceWindow<'w, 's> {
    mains: Query<'w, 's, Entity, With<Main>>,
    host_windows: Query<'w, 's, &'static HostWindow>,
    focused: FocusedWindow<'w, 's>,
    hierarchy: WindowHierarchy<'w, 's>,
}

impl SpaceWindow<'_, '_> {
    fn for_webview(&self, webview: Entity) -> Option<(Entity, Entity)> {
        let window = self
            .host_windows
            .get(webview)
            .ok()
            .map(|host| host.0)
            .or_else(|| self.focused.entity())?;
        Some((window, self.main(window)?))
    }

    fn focused(&self) -> Option<(Entity, Entity)> {
        let window = self.focused.entity()?;
        Some((window, self.main(window)?))
    }

    fn main(&self, window: Entity) -> Option<Entity> {
        self.mains
            .iter()
            .find(|main| self.hierarchy.get(*main) == Some(window))
    }

    fn window_of(&self, entity: Entity) -> Option<Entity> {
        self.hierarchy.get(entity)
    }
}

fn respond_spaces_spawn(
    mut reader: MessageReader<SpacesPageSpawnRequest>,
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

use std::path::Path;

use bevy_app::prelude::*;
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::Commands;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::chat::SlashCommand;
use vmux_api::command_bar::{CommandBarOpenEvent, CommandBarPromptContext, OpenId};
use vmux_api::open_target::OpenTarget;
use vmux_ecs::PageMetadata;
use vmux_ecs::{KeyboardOwner, PagePresented, UiPageReady};
use vmux_feature::command::{
    ClaimedUrl, CommandBarContextSnapshot, CommandBarPagesSnapshot, CommandBarProjectRoots,
    CommandBarWorkSnapshot, ContributedAgentModels, ContributedAgentModes, ContributedCommand,
    ContributedPage,
};
use vmux_feature::command::{CommandBarOpenProjection, CommandBarProjector};
use vmux_feature::manifest::FeaturePlugin;
use vmux_i18n::Locale;

use vmux_contract::launcher::{HostsLauncher, InlineTransitionRequested};
use vmux_contract::layout::tab::{Tab, TabWorkspace, TabWorktree};
use vmux_feature::command::ResolvedLocale;

use crate::tab_gather::TabGather;

#[vmux_page::page]
pub struct StartPlugin;

impl Plugin for StartPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FeaturePlugin::new(crate::Feature::MANIFEST));
        #[cfg(feature = "ui")]
        app.add_plugins(crate::ui::StartPage::plugin());
        app.add_plugins(
            vmux_ecs::page::PageManifestPlugin::new(Self::manifest())
                .hosted(vmux_ecs::page::HostedPage::page(Self::url(), "Start")),
        )
        .add_message::<InlineTransitionRequested>()
        .add_systems(Startup, prewarm)
        .add_systems(
            Update,
            (
                mark_launcher.before(crate::workspace::Binding),
                begin_inline,
                ApplyDeferred,
                sync_pages.after(crate::workspace::Binding),
            )
                .chain(),
        );
        app.add_plugins((
            crate::workspace::WorkspacePlugin,
            crate::branches::BranchesPlugin,
        ))
        .add_observer(focus_command_bar)
        .add_observer(focus_ready)
        .add_systems(PostUpdate, focus_presented);
    }
}

fn prewarm(mut commands: Commands) {
    commands.spawn(vmux_ecs::page::PrewarmPage::exact(
        StartPlugin::url(),
        "Start",
        2,
    ));
}

#[derive(Component)]
struct StartWorkSynced;

#[derive(Component)]
struct GitProjection(Option<vmux_git::worktree::RepoInfo>);

#[derive(Component)]
struct ProjectRowsProjection(Vec<vmux_api::space::ProjectRow>);

#[derive(Component, Default)]
struct CommandBarFocusRevision(u64);

#[derive(EntityEvent)]
struct CommandBarFocusRequested {
    #[event_target]
    webview: Entity,
}

#[derive(SystemParam)]
struct LauncherTabContext<'w, 's> {
    directories: Query<'w, 's, Ref<'static, vmux_feature::command::CommandBarWorkDirectory>>,
    parents: Query<'w, 's, &'static ChildOf>,
    tabs: Query<
        'w,
        's,
        (
            Ref<'static, Tab>,
            Option<Ref<'static, TabWorkspace>>,
            Option<Ref<'static, TabWorktree>>,
        ),
    >,
}

impl LauncherTabContext<'_, '_> {
    fn tab(&self, webview: Entity) -> Option<Entity> {
        let mut current = webview;
        for _ in 0..32 {
            if self.tabs.contains(current) {
                return Some(current);
            }
            current = self.parents.get(current).ok()?.parent();
        }
        None
    }

    fn changed(&self, webview: Entity, tab: Option<Entity>) -> bool {
        if self
            .directories
            .get(webview)
            .is_ok_and(|cwd| cwd.is_changed())
        {
            return true;
        }
        tab.is_some_and(|tab| {
            self.tabs.get(tab).is_ok_and(|(tab, ws, wt)| {
                tab.is_changed()
                    || ws.as_ref().is_some_and(Ref::is_changed)
                    || wt.as_ref().is_some_and(Ref::is_changed)
            })
        })
    }

    fn cwd(&self, webview: Entity, tab: Option<Entity>) -> String {
        if let Ok(cwd) = self.directories.get(webview) {
            return cwd.0.clone();
        }
        tab.and_then(|tab| self.tabs.get(tab).ok())
            .and_then(|(tab, ws, _)| {
                tab.startup_dir
                    .clone()
                    .or_else(|| ws.as_ref().map(|ws| ws.project_dir.clone()))
            })
            .unwrap_or_default()
    }
}

#[derive(SystemParam)]
struct StartPromptProjector<'w, 's> {
    spaces: vmux_contract::layout::space::SpaceHierarchy<'w, 's>,
    context: Single<'w, 's, Ref<'static, CommandBarContextSnapshot>>,
    pages: Single<'w, 's, Ref<'static, CommandBarPagesSnapshot>>,
    projects: Single<'w, 's, Ref<'static, CommandBarProjectRoots>>,
    work: Single<'w, 's, Ref<'static, CommandBarWorkSnapshot>>,
    tab_gather: TabGather<'w, 's>,
    projector: CommandBarProjector<'w, 's>,
    locales: Query<'w, 's, Ref<'static, ResolvedLocale>>,
}

impl StartPromptProjector<'_, '_> {
    fn is_changed(&self) -> bool {
        self.context.is_changed()
            || self.pages.is_changed()
            || self.projects.is_changed()
            || self.work.is_changed()
            || self
                .locales
                .iter()
                .next()
                .is_some_and(|locale| locale.is_changed())
    }

    fn project(
        &self,
        active_tab: Option<Entity>,
        webview: Entity,
        cwd: String,
        git: Option<&vmux_git::worktree::RepoInfo>,
        mut projects: Vec<vmux_api::space::ProjectRow>,
    ) -> CommandBarOpenEvent {
        let locale = self
            .locales
            .iter()
            .next()
            .map(|locale| locale.0.clone())
            .unwrap_or_else(Locale::preferred);
        let context_label = self.context.label.clone();
        let mut payload = self.projector.project(CommandBarOpenProjection {
            open_id: OpenId::NONE,
            native_windowed: false,
            context: (**self.context).clone(),
            url: String::new(),
            pages: (**self.pages).clone(),
            projects: (**self.projects).clone(),
            work: (**self.work).clone(),
            locale: locale.clone(),
            tabs: self.tab_gather.tabs(active_tab, &context_label, &locale),
            target: Some(OpenTarget::InPlace),
        });
        let base = CommandBarPromptContext {
            slash_commands: SlashCommand::entries(false, |key| locale.translate(key)),
            space_id: self.spaces.id(webview).unwrap_or_default(),
            offline_only: self.spaces.offline_only(webview),
            ..Default::default()
        };
        payload.prompt_context = if cwd.is_empty() {
            base
        } else {
            let path = Path::new(&cwd);
            let is_git_repo = git.is_some() || path.join(".git").exists();
            let workspace_name = git
                .map(vmux_git::worktree::RepoInfo::main_worktree_name)
                .or_else(|| {
                    path.file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .filter(|n| !n.is_empty())
                })
                .unwrap_or_else(|| cwd.clone());
            CommandBarPromptContext {
                workspace_name,
                cwd,
                is_git_repo,
                is_worktree: git.is_some_and(|i| i.is_worktree),
                branch: git.map(|i| i.branch.clone()).unwrap_or_default(),
                base_ref: git.map(|i| i.base_ref.clone()).unwrap_or_default(),
                uncommitted: git.map(|i| i.uncommitted).unwrap_or(0),
                ahead: git.map(|i| i.ahead).unwrap_or(0),
                ..base
            }
        };
        let directory = git
            .map(|info| info.main_worktree_root().to_string_lossy().into_owned())
            .unwrap_or_else(|| payload.prompt_context.cwd.clone());
        let selected = vmux_api::space::ProjectRow::for_directory(&projects, &directory)
            .map(|project| project.path.clone());
        for project in &mut projects {
            project.is_active = selected.as_ref() == Some(&project.path);
        }
        payload.prompt_context.projects = projects;
        payload
    }
}

#[derive(SystemParam)]
struct ContributionChanges<'w, 's> {
    changed: Query<
        'w,
        's,
        (),
        Or<(
            Changed<ContributedPage>,
            Changed<ContributedCommand>,
            Changed<ClaimedUrl>,
            Changed<ContributedAgentModels>,
            Changed<ContributedAgentModes>,
            Changed<vmux_contract::layout::space::SpaceOfflineMode>,
        )>,
    >,
    removed_pages: RemovedComponents<'w, 's, ContributedPage>,
    removed_commands: RemovedComponents<'w, 's, ContributedCommand>,
    removed_claims: RemovedComponents<'w, 's, ClaimedUrl>,
    removed_models: RemovedComponents<'w, 's, ContributedAgentModels>,
    removed_modes: RemovedComponents<'w, 's, ContributedAgentModes>,
}

impl ContributionChanges<'_, '_> {
    fn is_changed(&mut self) -> bool {
        let page = self.removed_pages.read().count() > 0;
        let command = self.removed_commands.read().count() > 0;
        let claim = self.removed_claims.read().count() > 0;
        let model = self.removed_models.read().count() > 0;
        let mode = self.removed_modes.read().count() > 0;
        !self.changed.is_empty() || page || command || claim || model || mode
    }
}

#[derive(SystemParam)]
struct SpaceSelectorProjectRows<'w, 's> {
    active_space: vmux_contract::layout::space::FocusedSpace<'w, 's>,
    hierarchy: vmux_contract::layout::space::SpaceHierarchy<'w, 's>,
    rows: Query<'w, 's, &'static vmux_contract::space::SpaceSelectorProjects>,
}

impl SpaceSelectorProjectRows<'_, '_> {
    fn selector_rows(&self, entity: Entity) -> Vec<vmux_api::space::ProjectRow> {
        let space = self
            .hierarchy
            .get(entity)
            .or_else(|| self.active_space.entity());
        space
            .and_then(|space| self.rows.get(space).ok())
            .map(|projects| projects.0.clone())
            .unwrap_or_default()
    }
}

fn sync_pages(
    tab_context: LauncherTabContext,
    prompt_projector: StartPromptProjector,
    mut contributions: ContributionChanges,
    focused: vmux_contract::layout::stack::FocusedStack,
    starts: Populated<
        (
            Entity,
            &PageMetadata,
            Has<StartWorkSynced>,
            Option<Ref<KeyboardOwner>>,
            Option<&GitProjection>,
            Option<&ProjectRowsProjection>,
        ),
        (
            With<HostsLauncher>,
            Without<crate::StartInlineTransitionView>,
        ),
    >,
    mut repo_info: Option<Single<&mut vmux_git::RepoInfoCache>>,
    space_projects: SpaceSelectorProjectRows,
    mut commands: Commands,
) {
    let focus_changed = focused.is_changed();
    let changed = contributions.is_changed() || focus_changed || prompt_projector.is_changed();
    for (e, meta, synced, keyboard, last_git, last_projects) in &starts {
        if !meta.url.starts_with(StartPlugin::url()) {
            continue;
        }
        let keyboard_target = keyboard.is_some();
        let keyboard_added = keyboard.is_some_and(|owner| owner.is_added());
        let tab = tab_context.tab(e);
        let projected_rows = space_projects.selector_rows(e);
        let projects_changed =
            last_projects.is_none_or(|projection| projection.0 != projected_rows);
        if !keyboard_target
            && synced
            && !changed
            && !projects_changed
            && !tab_context.changed(e, tab)
        {
            if let Some(cache) = repo_info.as_mut() {
                cache.bypass_change_detection().store.release(e);
            }
            continue;
        }
        let cwd = tab_context.cwd(e, tab);
        let git_info = repo_info.as_mut().and_then(|cache| {
            let cache = cache.bypass_change_detection();
            if cwd.is_empty() {
                cache.store.release(e);
                return None;
            }
            if keyboard_target {
                cache.store.observe_active(e, Path::new(&cwd))
            } else {
                cache.store.release(e);
                cache.store.snapshot(Path::new(&cwd))
            }
        });
        let git_changed = last_git.is_none_or(|projection| projection.0 != git_info);
        let focus_requested = keyboard_target && (!synced || keyboard_added || focus_changed);
        if !changed
            && synced
            && !focus_requested
            && !git_changed
            && !projects_changed
            && !tab_context.changed(e, tab)
        {
            continue;
        }
        commands.entity(e).insert((
            GitProjection(git_info.clone()),
            ProjectRowsProjection(projected_rows.clone()),
        ));
        let payload = prompt_projector.project(tab, e, cwd, git_info.as_ref(), projected_rows);
        commands.trigger(vmux_ecs::UiStateWrite::<
            vmux_api::command_bar::CommandBarUiState,
        >::from_event(e, &payload));
        if focus_requested {
            commands.trigger(CommandBarFocusRequested { webview: e });
        }
        commands.entity(e).try_insert(StartWorkSynced);
    }
}

fn focus_ready(
    event: On<UiPageReady>,
    starts: Query<
        &PageMetadata,
        (
            With<HostsLauncher>,
            With<KeyboardOwner>,
            Without<crate::StartInlineTransitionView>,
        ),
    >,
    mut commands: Commands,
) {
    if starts
        .get(event.page)
        .is_ok_and(|metadata| metadata.url.starts_with(StartPlugin::url()))
    {
        commands.trigger(CommandBarFocusRequested {
            webview: event.page,
        });
    }
}

type PresentedLauncher = (
    With<HostsLauncher>,
    With<KeyboardOwner>,
    With<PagePresented>,
    Without<crate::StartInlineTransitionView>,
    Without<vmux_contract::layout::surface::SurfaceBlocked>,
);

fn focus_presented(
    starts: Query<
        (Entity, &PageMetadata),
        (
            PresentedLauncher,
            Or<(
                Added<KeyboardOwner>,
                Added<PagePresented>,
                Added<vmux_contract::layout::surface::SurfacePresentationReady>,
            )>,
        ),
    >,
    ready_starts: Query<&PageMetadata, PresentedLauncher>,
    mut unblocked: RemovedComponents<vmux_contract::layout::surface::SurfaceBlocked>,
    mut commands: Commands,
) {
    let mut seen = Vec::new();
    for (webview, metadata) in &starts {
        if metadata.url.starts_with(StartPlugin::url()) {
            seen.push(webview);
            commands.trigger(CommandBarFocusRequested { webview });
        }
    }
    for webview in unblocked.read() {
        if !seen.contains(&webview)
            && ready_starts
                .get(webview)
                .is_ok_and(|metadata| metadata.url.starts_with(StartPlugin::url()))
        {
            commands.trigger(CommandBarFocusRequested { webview });
        }
    }
}

fn focus_command_bar(
    trigger: On<CommandBarFocusRequested>,
    mut revisions: Query<&mut CommandBarFocusRevision>,
    mut commands: Commands,
) {
    let webview = trigger.event().webview;
    let next = match revisions.get_mut(webview) {
        Ok(mut revision) => {
            revision.0 = revision.0.wrapping_add(1).max(1);
            revision.0
        }
        Err(_) => {
            commands
                .entity(webview)
                .try_insert(CommandBarFocusRevision(1));
            1
        }
    };
    let effect = vmux_api::command_bar::CommandBarFocusEffect { revision: next };
    commands.trigger(vmux_ecs::UiStateWrite::<
        vmux_api::command_bar::CommandBarUiState,
    >::from_event(webview, &effect));
}

fn mark_launcher(
    starts: Populated<(
        Entity,
        &PageMetadata,
        Has<vmux_ecs::page::HostsPage>,
        Has<HostsLauncher>,
        Has<StartWorkSynced>,
        Has<crate::StartInlineTransitionView>,
    )>,
    mut commands: Commands,
) {
    for (entity, meta, hosts_page, launcher, synced, transitioning) in starts.iter() {
        if hosts_page && meta.url.starts_with(StartPlugin::url()) && !launcher {
            commands.entity(entity).try_insert((
                HostsLauncher,
                vmux_feature::command::CommandBarState::default(),
            ));
        } else if !meta.url.starts_with(StartPlugin::url())
            && (launcher || synced)
            && !transitioning
        {
            commands.entity(entity).remove::<(
                HostsLauncher,
                vmux_feature::command::CommandBarState,
                StartWorkSynced,
                GitProjection,
                ProjectRowsProjection,
            )>();
        }
    }
}

fn begin_inline(
    mut requests: PopulatedMessageReader<InlineTransitionRequested>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let mut changed = false;
    for request in requests.read() {
        changed = true;
        commands
            .entity(request.stack)
            .try_insert(crate::StartInlineTransition {
                webview: request.webview,
                navigation: None,
            });
        commands
            .entity(request.webview)
            .try_insert(crate::StartInlineTransitionView);
    }
    if changed && let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::prelude::Resource;
    use vmux_api::command_bar::CommandBarUiState;
    #[cfg(feature = "ui")]
    use vmux_api::input::{KeyClaimsUiState, KeyContextRequest};
    #[cfg(feature = "ui")]
    use vmux_api::{BinEvent, UiEventPermissions};
    use vmux_ecs::UiStateWrite;
    use vmux_ecs::page::PageManifest;
    use vmux_git::worktree;

    #[derive(Resource, Default)]
    struct EmittedIds(Vec<(&'static str, u64)>);

    fn capture_state(
        trigger: On<UiStateWrite<CommandBarUiState>>,
        mut emitted: ResMut<EmittedIds>,
    ) {
        let patch = &trigger.event().update;
        let entry = if patch.snapshot.is_some() {
            ("snapshot", 0)
        } else if let Some(effect) = &patch.focus {
            ("focus", effect.revision)
        } else {
            ("other", 0)
        };
        emitted.0.push(entry);
    }

    struct StartFocusFixture(App);

    impl StartFocusFixture {
        fn start() -> Self {
            let mut app = App::new();
            app.add_plugins((
                bevy_app::TaskPoolPlugin::default(),
                vmux_ecs::time::TimePlugin,
                vmux_ecs::OperationPlugin,
                vmux_ecs::UiIpcPlugin,
                worktree::JobsPlugin,
                vmux_feature::RegistryPlugin,
                worktree::CheckoutPlugin,
                StartPlugin,
            ))
            .init_resource::<EmittedIds>()
            .add_observer(capture_state);
            Self(app)
        }

        fn request_focus(&mut self, webview: Entity) {
            self.0
                .world_mut()
                .trigger(CommandBarFocusRequested { webview });
            self.0.update();
        }
    }

    #[test]
    fn start_plugin_registers_manifest_before_startup() {
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::time::TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_ecs::UiIpcPlugin,
            worktree::JobsPlugin,
            vmux_feature::RegistryPlugin,
            worktree::CheckoutPlugin,
            StartPlugin,
        ));
        let mut q = app.world_mut().query::<&PageManifest>();
        assert!(q.iter(app.world()).any(|m| m.url == StartPlugin::url()));
    }

    #[test]
    fn completed_session_transitions_release_the_hidden_launcher() {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_ecs::time::TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_ecs::UiIpcPlugin,
            worktree::JobsPlugin,
            vmux_feature::RegistryPlugin,
            worktree::CheckoutPlugin,
            StartPlugin,
        ));
        let page = app
            .world_mut()
            .spawn((
                vmux_ecs::page::HostsPage,
                HostsLauncher,
                StartWorkSynced,
                crate::StartInlineTransitionView,
                PageMetadata {
                    url: "vmux://sessions/failed-resume".into(),
                    ..Default::default()
                },
            ))
            .id();
        let non_host = app
            .world_mut()
            .spawn(PageMetadata {
                url: StartPlugin::url().into(),
                ..Default::default()
            })
            .id();
        app.world_mut().run_schedule(Update);
        assert!(app.world().get::<HostsLauncher>(page).is_some());
        assert!(app.world().get::<HostsLauncher>(non_host).is_none());
        app.world_mut()
            .entity_mut(page)
            .remove::<crate::StartInlineTransitionView>();
        app.world_mut().run_schedule(Update);
        assert!(app.world().get::<HostsLauncher>(page).is_none());
        assert!(app.world().get::<StartWorkSynced>(page).is_none());
        app.world_mut().get_mut::<PageMetadata>(page).unwrap().url = StartPlugin::url().into();
        app.world_mut().run_schedule(Update);
        assert!(app.world().get::<HostsLauncher>(page).is_some());
    }

    #[test]
    #[cfg(feature = "ui")]
    fn start_page_allows_keyboard_routing() {
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::time::TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_ecs::UiIpcPlugin,
            worktree::JobsPlugin,
            vmux_feature::RegistryPlugin,
            worktree::CheckoutPlugin,
            StartPlugin,
        ));
        app.world_mut().run_schedule(PreStartup);
        let mut permissions = app.world_mut().query::<&UiEventPermissions>();

        assert!(
            vmux_api::page::UiPermissionQuery::new(
                StartPlugin::url(),
                KeyContextRequest::PERMISSION,
            )
            .allowed_by(permissions.iter(app.world()))
        );
        assert!(
            vmux_api::page::UiPermissionQuery::new(
                StartPlugin::url(),
                KeyClaimsUiState::PERMISSION,
            )
            .allowed_by(permissions.iter(app.world()))
        );
    }

    #[test]
    fn a_transition_whose_page_already_closed_is_skipped() {
        let mut app = App::new();
        app.add_message::<InlineTransitionRequested>()
            .add_systems(Update, begin_inline);
        let stack = app.world_mut().spawn_empty().id();
        let webview = app.world_mut().spawn_empty().id();
        app.world_mut().entity_mut(webview).despawn();

        app.world_mut()
            .write_message(InlineTransitionRequested { stack, webview });
        app.update();

        assert!(
            app.world()
                .get::<crate::StartInlineTransition>(stack)
                .is_some(),
            "the surviving half of the transition still applies"
        );
    }

    #[test]
    fn presented_start_reclaims_prompt_focus_once_without_focusing_prewarmed_pages() {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_ecs::time::TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_ecs::UiIpcPlugin,
            worktree::JobsPlugin,
            vmux_feature::RegistryPlugin,
            worktree::CheckoutPlugin,
            StartPlugin,
        ))
        .init_resource::<EmittedIds>()
        .add_observer(capture_state);
        let metadata = PageMetadata {
            url: StartPlugin::url().to_string(),
            ..Default::default()
        };
        let selected = app
            .world_mut()
            .spawn((
                HostsLauncher,
                StartWorkSynced,
                KeyboardOwner,
                metadata.clone(),
            ))
            .id();
        app.world_mut()
            .spawn((HostsLauncher, PagePresented, metadata));
        app.update();
        app.world_mut().resource_mut::<EmittedIds>().0.clear();
        app.world_mut().entity_mut(selected).insert(PagePresented);
        app.update();
        assert_eq!(app.world().resource::<EmittedIds>().0, [("focus", 1)]);
        app.update();
        assert_eq!(app.world().resource::<EmittedIds>().0, [("focus", 1)]);
    }

    #[test]
    fn selected_start_requests_prompt_focus_after_its_document_is_ready() {
        let mut fixture = StartFocusFixture::start();
        let metadata = PageMetadata {
            url: StartPlugin::url().to_string(),
            ..Default::default()
        };
        let selected = fixture
            .0
            .world_mut()
            .spawn((HostsLauncher, KeyboardOwner, metadata.clone()))
            .id();
        let dormant = fixture.0.world_mut().spawn((HostsLauncher, metadata)).id();
        let another = fixture
            .0
            .world_mut()
            .spawn((
                HostsLauncher,
                KeyboardOwner,
                PageMetadata {
                    url: "vmux://sessions/".to_string(),
                    ..Default::default()
                },
            ))
            .id();
        for page in [selected, dormant, another] {
            fixture.0.world_mut().trigger(UiPageReady { page });
        }
        fixture.0.update();
        assert_eq!(fixture.0.world().resource::<EmittedIds>().0, [("focus", 1)]);
    }

    #[test]
    fn first_focus_effect_starts_at_one() {
        let mut fixture = StartFocusFixture::start();
        let webview = fixture.0.world_mut().spawn_empty().id();

        fixture.request_focus(webview);

        let emitted = &fixture.0.world().resource::<EmittedIds>().0;
        assert_eq!(emitted, &[("focus", 1)]);
    }

    #[test]
    fn repeated_focus_effects_advance_the_revision() {
        let mut fixture = StartFocusFixture::start();
        let webview = fixture.0.world_mut().spawn_empty().id();

        fixture.request_focus(webview);
        fixture.request_focus(webview);

        let emitted = &fixture.0.world().resource::<EmittedIds>().0;
        assert_eq!(emitted, &[("focus", 1), ("focus", 2)]);
    }

    #[test]
    fn unblocking_warm_start_page_requests_prompt_focus() {
        let mut fixture = StartFocusFixture::start();
        let metadata = PageMetadata {
            url: StartPlugin::url().to_string(),
            ..Default::default()
        };
        let warm = fixture
            .0
            .world_mut()
            .spawn((
                HostsLauncher,
                StartWorkSynced,
                KeyboardOwner,
                PagePresented,
                vmux_contract::layout::surface::SurfaceBlocked,
                metadata,
            ))
            .id();
        fixture.0.update();
        assert!(fixture.0.world().resource::<EmittedIds>().0.is_empty());

        fixture
            .0
            .world_mut()
            .entity_mut(warm)
            .remove::<vmux_contract::layout::surface::SurfaceBlocked>();
        fixture.0.update();
        assert_eq!(fixture.0.world().resource::<EmittedIds>().0, [("focus", 1)]);
    }
}

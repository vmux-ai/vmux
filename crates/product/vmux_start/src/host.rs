use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::command_bar::{CommandBarFocusEffect, CommandBarUiState};
use vmux_api::space::ProjectRow;
use vmux_contract::launcher::{HostsLauncher, InlineTransitionRequested};
use vmux_contract::layout::surface::{SurfaceBlocked, SurfacePresentationReady};
use vmux_ecs::page::{HostedPage, HostsPage, PageManifestPlugin, PrewarmPage};
use vmux_ecs::{JobWake, KeyboardOwner, PageMetadata, PagePresented, UiPageReady, UiStateWrite};
use vmux_git::worktree::RepoInfo;
use vmux_manifest::command::CommandBarState;
use vmux_manifest::manifest::ManifestPlugin;

use crate::sync::{
    GatheredLauncherTabs, LauncherSyncInput, PendingLauncherSync, StartSyncPlugin, StartSyncSet,
};

#[vmux_page::page]
pub struct StartPlugin;

impl Plugin for StartPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ManifestPlugin::new(crate::Feature::MANIFEST));
        #[cfg(feature = "ui")]
        app.add_plugins(crate::ui::StartPage::plugin());
        app.add_plugins((
            PageManifestPlugin::new(Self::manifest())
                .hosted(HostedPage::page(Self::url(), "Start")),
            StartSyncPlugin,
        ))
        .add_message::<InlineTransitionRequested>()
        .add_systems(Startup, prewarm)
        .add_systems(
            Update,
            (
                mark_launcher.before(crate::workspace::Binding),
                begin_inline,
            )
                .chain(),
        )
        .configure_sets(
            Update,
            StartSyncSet
                .after(begin_inline)
                .after(crate::workspace::Binding),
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
    commands.spawn(PrewarmPage::exact(StartPlugin::url(), "Start", 2));
}

#[derive(Component)]
pub(crate) struct StartWorkSynced;

#[derive(Component)]
pub(crate) struct GitProjection(pub(crate) Option<RepoInfo>);

#[derive(Component)]
pub(crate) struct ProjectRowsProjection(pub(crate) Vec<ProjectRow>);

#[derive(Component, Default)]
struct CommandBarFocusRevision(u64);

#[derive(EntityEvent)]
pub(crate) struct CommandBarFocusRequested {
    #[event_target]
    pub(crate) webview: Entity,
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

fn focus_presented(
    starts: Query<
        (Entity, &PageMetadata),
        (
            With<HostsLauncher>,
            With<KeyboardOwner>,
            With<PagePresented>,
            Without<crate::StartInlineTransitionView>,
            Without<SurfaceBlocked>,
            Or<(
                Added<KeyboardOwner>,
                Added<PagePresented>,
                Added<SurfacePresentationReady>,
            )>,
        ),
    >,
    ready_starts: Query<
        &PageMetadata,
        (
            With<HostsLauncher>,
            With<KeyboardOwner>,
            With<PagePresented>,
            Without<crate::StartInlineTransitionView>,
            Without<SurfaceBlocked>,
        ),
    >,
    mut unblocked: RemovedComponents<SurfaceBlocked>,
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
    let effect = CommandBarFocusEffect { revision: next };
    commands.trigger(UiStateWrite::<CommandBarUiState>::from_event(
        webview, &effect,
    ));
}

fn mark_launcher(
    starts: Populated<(
        Entity,
        &PageMetadata,
        Has<HostsPage>,
        Has<HostsLauncher>,
        Has<StartWorkSynced>,
        Has<crate::StartInlineTransitionView>,
    )>,
    mut commands: Commands,
) {
    for (entity, meta, hosts_page, launcher, synced, transitioning) in starts.iter() {
        if hosts_page && meta.url.starts_with(StartPlugin::url()) && !launcher {
            commands
                .entity(entity)
                .try_insert((HostsLauncher, CommandBarState::default()));
        } else if !meta.url.starts_with(StartPlugin::url())
            && (launcher || synced)
            && !transitioning
        {
            commands.entity(entity).remove::<(
                HostsLauncher,
                CommandBarState,
                StartWorkSynced,
                GitProjection,
                ProjectRowsProjection,
                LauncherSyncInput,
                PendingLauncherSync,
                GatheredLauncherTabs,
            )>();
        }
    }
}

fn begin_inline(
    mut requests: PopulatedMessageReader<InlineTransitionRequested>,
    wake: Option<Res<JobWake>>,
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
    use vmux_api::page::{UiPermissionCheck, UiPermissionQuery};
    #[cfg(feature = "ui")]
    use vmux_api::{BinEvent, UiEventPermissions};
    use vmux_ecs::UiStateWrite;
    use vmux_ecs::page::PageManifest;
    use vmux_ecs::time::TimePlugin;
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
                TimePlugin,
                vmux_ecs::OperationPlugin,
                vmux_ecs::UiIpcPlugin,
                worktree::JobsPlugin,
                vmux_manifest::RegistryPlugin,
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
            TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_ecs::UiIpcPlugin,
            worktree::JobsPlugin,
            vmux_manifest::RegistryPlugin,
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
            TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_ecs::UiIpcPlugin,
            worktree::JobsPlugin,
            vmux_manifest::RegistryPlugin,
            worktree::CheckoutPlugin,
            StartPlugin,
        ));
        let page = app
            .world_mut()
            .spawn((
                HostsPage,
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
            TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_ecs::UiIpcPlugin,
            worktree::JobsPlugin,
            vmux_manifest::RegistryPlugin,
            worktree::CheckoutPlugin,
            StartPlugin,
        ));
        app.world_mut().run_schedule(PreStartup);
        let mut permissions = app.world_mut().query::<&UiEventPermissions>();

        assert!(bool::from(UiPermissionCheck(
            UiPermissionQuery {
                page_url: StartPlugin::url(),
                permission: KeyContextRequest::PERMISSION,
            },
            permissions.iter(app.world()),
        )));
        assert!(bool::from(UiPermissionCheck(
            UiPermissionQuery {
                page_url: StartPlugin::url(),
                permission: KeyClaimsUiState::PERMISSION,
            },
            permissions.iter(app.world()),
        )));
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
            TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_ecs::UiIpcPlugin,
            worktree::JobsPlugin,
            vmux_manifest::RegistryPlugin,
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
                SurfaceBlocked,
                metadata,
            ))
            .id();
        fixture.0.update();
        assert!(fixture.0.world().resource::<EmittedIds>().0.is_empty());

        fixture
            .0
            .world_mut()
            .entity_mut(warm)
            .remove::<SurfaceBlocked>();
        fixture.0.update();
        assert_eq!(fixture.0.world().resource::<EmittedIds>().0, [("focus", 1)]);
    }
}

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};
use vmux_git::worktree;

use vmux_ecs::page::{PageActivated, PageReady};
use vmux_ecs::time as ecs_time;
use vmux_ecs::{OperationError, PageMetadata, UiStateWrite};
use vmux_git::state::{PageContext, RepositoryUiState};
use vmux_git::worktree::{
    CheckoutInfo, InitCheckout, InitialSnapshot, WorktreeInfo, WorktreeRegistration,
};
use vmux_test::{Driver, TempDir, TestCorePlugins};

use crate::cef::Browser;
use crate::page_slot::Current;
use crate::stack::StackBundle;
use crate::tab::{Tab, TabDirDecided};

use super::git_page::GitPagePlugin;
use super::*;
use crate::tab::{TabWorkspace, TabWorktree};

#[derive(Resource, Default)]
struct ContextWrites(Vec<PageContext>);

#[derive(Resource, Default)]
struct WorkspaceWrites(Vec<Entity>, Vec<String>);

fn capture_context(
    trigger: On<UiStateWrite<RepositoryUiState>>,
    mut writes: ResMut<ContextWrites>,
) {
    if let Some(context) = &trigger.event().update.context {
        writes.0.push(context.clone());
    }
}

fn capture_workspace(
    trigger: On<UiStateWrite<RepositoryUiState>>,
    mut writes: ResMut<WorkspaceWrites>,
) {
    if let Some(workspace) = &trigger.event().update.workspace {
        writes.0.push(trigger.event().webview);
        writes.1.push(workspace.error.clone());
    }
}

struct WorkspaceProbe {
    app: App,
    tab: Entity,
    webview: Entity,
}

impl WorkspaceProbe {
    fn new(root: &Path) -> Self {
        let mut app = App::new();
        app.world_mut().spawn((
            Name::new("Managed worktree root"),
            ManagedWorktreeRoot(root.to_path_buf()),
        ));
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            TestCorePlugins,
            worktree::JobsPlugin,
            crate::worktree::CheckoutPlugin,
            PageContextPlugin,
        ));
        let tab = app.world_mut().spawn(Tab::default()).id();
        let webview = app.world_mut().spawn(ChildOf(tab)).id();
        Self { app, tab, webview }
    }

    fn request(&mut self, path: &Path, branch: &str, checkout: &str) {
        self.app.world_mut().trigger(vmux_ecs::UiEvent {
            page: self.webview,
            payload: ProjectActivateRequest {
                path: path.to_string_lossy().into_owned(),
                branch: branch.into(),
                checkout: checkout.into(),
                pane_id: None,
            },
        });
        self.app.world_mut().flush();
    }

    fn settle(&mut self) {
        let tab = self.tab;
        Driver(&mut self.app)
            .drive_until(Duration::from_secs(5), |world| {
                world.get::<PendingWorkspaceSelection>(tab).is_none()
            })
            .expect("workspace activation did not finish");
    }
}

fn spawn_git_page(app: &mut App, browser: bool) -> Entity {
    let tab = app
        .world_mut()
        .spawn(Tab {
            startup_dir: Some("/tmp/repo".to_string()),
            ..Default::default()
        })
        .id();
    let mut page = app.world_mut().spawn((
        PageMetadata {
            url: "git://tmp/repo".to_string(),
            ..Default::default()
        },
        ChildOf(tab),
    ));
    if browser {
        page.insert(Browser);
    }
    page.id()
}

#[test]
fn a_ready_git_surface_receives_context_from_its_slot_even_before_parent_binding() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        GitPagePlugin,
    ))
    .init_resource::<ContextWrites>()
    .add_observer(capture_context);
    let tab = app
        .world_mut()
        .spawn(Tab {
            startup_dir: Some("/tmp/owning-checkout".to_string()),
            ..Default::default()
        })
        .id();
    let page = app
        .world_mut()
        .spawn((
            Browser,
            PageReady,
            PageMetadata {
                url: "git://".to_string(),
                ..Default::default()
            },
        ))
        .id();
    app.update();
    app.world_mut()
        .spawn((StackBundle::default(), ChildOf(tab)))
        .insert(Current {
            surface: Some(page),
            metadata: PageMetadata::default(),
        });
    app.update();
    let writes = &app.world().resource::<ContextWrites>().0;
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].working_directory, "/tmp/owning-checkout");
    assert_eq!(writes[0].page_url, "git://");
}

#[test]
fn git_page_ready_publishes_page_context() {
    let mut app = App::new();
    app.init_resource::<ContextWrites>()
        .add_plugins(GitPagePlugin)
        .add_observer(capture_context);
    let webview = spawn_git_page(&mut app, false);

    app.world_mut()
        .trigger(vmux_ecs::UiPageReady { page: webview });
    app.update();

    let writes = &app.world().resource::<ContextWrites>().0;
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].page_url, "git://tmp/repo");
}

#[test]
fn git_page_metadata_publishes_context_before_page_ready() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        GitPagePlugin,
    ))
    .init_resource::<ContextWrites>()
    .add_observer(capture_context);
    spawn_git_page(&mut app, true);

    app.update();

    let writes = &app.world().resource::<ContextWrites>().0;
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].page_url, "git://tmp/repo");
}

#[test]
fn activated_git_page_publishes_page_context() {
    let mut app = App::new();
    app.init_resource::<ContextWrites>()
        .add_plugins(GitPagePlugin)
        .add_observer(capture_context);
    let webview = spawn_git_page(&mut app, false);

    app.world_mut().trigger(PageActivated::new(webview));
    app.update();

    let writes = &app.world().resource::<ContextWrites>().0;
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].page_url, "git://tmp/repo");
}

#[test]
fn project_activation_updates_the_owning_tab_workspace() {
    let project = TempDir::new("vmux-layout-context").unwrap();
    let managed_root = TempDir::new("vmux-layout-context").unwrap();
    let mut app = App::new();
    app.world_mut().spawn((
        Name::new("Managed worktree root"),
        ManagedWorktreeRoot(managed_root.path().to_path_buf()),
    ));
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        ecs_time::TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_ecs::UiIpcPlugin,
        worktree::JobsPlugin,
        crate::worktree::CheckoutPlugin,
        PageContextPlugin,
    ));
    let tab = app.world_mut().spawn(Tab::default()).id();
    let webview = app.world_mut().spawn(ChildOf(tab)).id();

    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: webview,
        payload: ProjectActivateRequest {
            path: project.path().to_string_lossy().into_owned(),
            branch: String::new(),
            checkout: String::new(),
            pane_id: None,
        },
    });
    let deadline = Instant::now() + Duration::from_secs(2);
    while app.world().get::<TabWorkspace>(tab).is_none() {
        app.update();
        assert!(Instant::now() < deadline);
        thread::yield_now();
    }

    let expected = project.path().canonicalize().unwrap();
    let tab_state = app.world().get::<Tab>(tab).unwrap();
    let workspace = app.world().get::<TabWorkspace>(tab).unwrap();
    assert_eq!(
        tab_state.startup_dir.as_deref(),
        Some(expected.to_string_lossy().as_ref())
    );
    assert_eq!(
        workspace.project_dir,
        expected.to_string_lossy().into_owned()
    );
    assert!(app.world().get::<TabDirDecided>(tab).is_some());
}

#[test]
fn branch_activation_switches_the_tab_to_the_selected_checkout() {
    let repository = TempDir::new("vmux-layout-context").unwrap();
    fs::write(repository.path().join("README.md"), "vmux\n").unwrap();
    let source = CheckoutInfo::try_from(InitCheckout(repository.path())).unwrap();
    <()>::try_from(InitialSnapshot(&source, "Initialize")).unwrap();
    let checkout = repository.path().join(".worktrees/feature");
    WorktreeInfo::try_from((&source, checkout.as_path(), "feature", "HEAD")).unwrap();
    let managed_root = TempDir::new("vmux-layout-context").unwrap();
    let mut app = App::new();
    app.world_mut().spawn((
        Name::new("Managed worktree root"),
        ManagedWorktreeRoot(managed_root.path().to_path_buf()),
    ));
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        ecs_time::TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_ecs::UiIpcPlugin,
        worktree::JobsPlugin,
        crate::worktree::CheckoutPlugin,
        PageContextPlugin,
    ));
    let tab = app.world_mut().spawn(Tab::default()).id();
    let pane = app.world_mut().spawn((Pane, ChildOf(tab))).id();
    let webview = app.world_mut().spawn_empty().id();

    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: webview,
        payload: ProjectActivateRequest {
            path: repository.path().to_string_lossy().into_owned(),
            branch: "feature".into(),
            checkout: checkout.to_string_lossy().into_owned(),
            pane_id: Some(pane.to_bits()),
        },
    });
    app.world_mut().flush();
    assert_eq!(
        app.world()
            .get::<PendingWorkspaceSelection>(tab)
            .map(|pending| pending.branch.as_str()),
        Some("feature")
    );

    let deadline = Instant::now() + Duration::from_secs(10);
    while app.world().get::<TabWorktree>(tab).is_none() {
        app.update();
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(1));
    }

    let expected = checkout.canonicalize().unwrap();
    let tab_state = app.world().get::<Tab>(tab).unwrap();
    let worktree = app.world().get::<TabWorktree>(tab).unwrap();
    assert_eq!(
        tab_state.startup_dir.as_deref(),
        Some(expected.to_string_lossy().as_ref())
    );
    assert_eq!(worktree.branch, "feature");
    assert!(app.world().get::<PendingWorkspaceSelection>(tab).is_none());
}

#[test]
fn same_frame_branch_activations_keep_only_the_latest_selection() {
    let managed_root = TempDir::new("vmux-layout-context").unwrap();
    let mut app = App::new();
    app.world_mut().spawn((
        Name::new("Managed worktree root"),
        ManagedWorktreeRoot(managed_root.path().to_path_buf()),
    ));
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        ecs_time::TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_ecs::UiIpcPlugin,
        worktree::JobsPlugin,
        crate::worktree::CheckoutPlugin,
        PageContextPlugin,
    ));
    let tab = app.world_mut().spawn(Tab::default()).id();
    let pane = app.world_mut().spawn((Pane, ChildOf(tab))).id();
    let webview = app.world_mut().spawn_empty().id();

    for branch in ["first", "second"] {
        app.world_mut().trigger(vmux_ecs::UiEvent {
            page: webview,
            payload: ProjectActivateRequest {
                path: "/no/such/vmux-project".into(),
                branch: branch.into(),
                checkout: String::new(),
                pane_id: Some(pane.to_bits()),
            },
        });
    }
    app.world_mut().flush();

    let world = app.world_mut();
    let mut active = world.query::<(&ProjectActivation, &OperationTarget)>();
    let active = active.iter(world).collect::<Vec<_>>();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].0.branch, "second");
    assert_eq!(active[0].1.entity(), tab);
    let mut states = world.query::<&OperationState>();
    let states = states.iter(world).cloned().collect::<Vec<_>>();
    assert_eq!(states.len(), 2);
    assert!(states.contains(&OperationState::Canceled));
    assert!(states.contains(&OperationState::Running));
    assert_eq!(
        app.world()
            .get::<PendingWorkspaceSelection>(tab)
            .map(|pending| pending.branch.as_str()),
        Some("second")
    );
}

#[test]
fn pending_selection_matches_equivalent_project_paths() {
    let project = TempDir::new("vmux-layout-context").unwrap();
    let nested = project.path().join("nested");
    fs::create_dir_all(&nested).unwrap();
    let equivalent = nested.join("..").join("nested");
    let pending = PendingWorkspaceSelection::from((
        nested.to_string_lossy().into_owned(),
        "feature".into(),
        1,
    ));

    assert_eq!(
        pending.project_dir,
        String::from(ProjectDirPath(equivalent.to_string_lossy().as_ref()))
    );
}

#[test]
fn failed_branch_activation_rolls_back_the_pending_selection() {
    let managed_root = TempDir::new("vmux-layout-context").unwrap();
    let mut app = App::new();
    app.world_mut().spawn((
        Name::new("Managed worktree root"),
        ManagedWorktreeRoot(managed_root.path().to_path_buf()),
    ));
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        ecs_time::TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_ecs::UiIpcPlugin,
        worktree::JobsPlugin,
        crate::worktree::CheckoutPlugin,
        PageContextPlugin,
    ));
    let tab = app
        .world_mut()
        .spawn(Tab {
            startup_dir: Some("/before".into()),
            ..Default::default()
        })
        .id();
    let pane = app.world_mut().spawn((Pane, ChildOf(tab))).id();
    let webview = app.world_mut().spawn_empty().id();

    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: webview,
        payload: ProjectActivateRequest {
            path: "/no/such/vmux-project".into(),
            branch: "feature".into(),
            checkout: String::new(),
            pane_id: Some(pane.to_bits()),
        },
    });
    app.world_mut().flush();
    assert_eq!(
        app.world()
            .get::<PendingWorkspaceSelection>(tab)
            .map(|pending| pending.branch.as_str()),
        Some("feature")
    );

    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let world = app.world_mut();
        let mut operations = world.query::<&ProjectActivation>();
        let running = operations.iter(world).next().is_some();
        if !running {
            break;
        }
        app.update();
        assert!(Instant::now() < deadline);
        thread::yield_now();
    }

    assert!(app.world().get::<PendingWorkspaceSelection>(tab).is_none());
    assert_eq!(
        app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
        Some("/before")
    );
}

#[test]
fn removing_the_selection_or_its_tab_cancels_the_stale_activation() {
    for remove_tab in [false, true] {
        let managed = TempDir::new("vmux-layout-context").unwrap();
        let project = TempDir::new("vmux-layout-context").unwrap();
        let mut probe = WorkspaceProbe::new(managed.path());
        probe.request(project.path(), "", "");
        if remove_tab {
            probe.app.world_mut().despawn(probe.tab);
        } else {
            probe
                .app
                .world_mut()
                .entity_mut(probe.tab)
                .remove::<PendingWorkspaceSelection>();
        }
        probe.app.update();
        let mut states = probe
            .app
            .world_mut()
            .query_filtered::<&OperationState, With<OperationTargetRevision>>();
        assert!(
            states
                .iter(probe.app.world())
                .all(|state| *state == OperationState::Canceled)
        );
        assert!(probe.app.world().get::<TabWorkspace>(probe.tab).is_none());
    }
}

#[test]
fn discarded_branch_selection_removes_its_orphan_checkout() {
    let repository = TempDir::new("vmux-layout-context").unwrap();
    fs::write(repository.path().join("README.md"), "vmux\n").unwrap();
    let source = CheckoutInfo::try_from(InitCheckout(repository.path())).unwrap();
    <()>::try_from(InitialSnapshot(&source, "Initialize")).unwrap();
    assert!(
        Command::new("git")
            .current_dir(repository.path())
            .args(["branch", "feature"])
            .status()
            .unwrap()
            .success()
    );
    let managed = TempDir::new("vmux-layout-context").unwrap();
    let hook = repository.path().join(".git/hooks/post-checkout");
    fs::write(
        &hook,
        "#!/bin/sh\ncommon=$(git rev-parse --path-format=absolute --git-common-dir) || exit 1\ntouch \"$common/started\"\nwhile [ ! -f \"$common/release\" ]; do sleep 0.01; done\n",
    )
    .unwrap();
    fs::set_permissions(&hook, Permissions::from_mode(0o755)).unwrap();
    let mut probe = WorkspaceProbe::new(managed.path());
    probe.request(repository.path(), "feature", "");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !repository.path().join(".git/started").exists() {
        probe.app.update();
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(1));
    }
    let checkout = Vec::<WorktreeRegistration>::try_from(&source)
        .unwrap()
        .into_iter()
        .find(|row| row.branch.as_deref() == Some("feature"))
        .unwrap()
        .path;
    let world = probe.app.world_mut();
    let mut work = world.query::<&CheckoutWork>();
    let operation = work.single(world).unwrap().0;
    probe.app.world_mut().despawn(probe.tab);
    fs::write(repository.path().join(".git/release"), []).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while probe.app.world().get::<OperationState>(operation) != Some(&OperationState::Canceled) {
        probe.app.update();
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(1));
    }
    assert!(!checkout.exists());
    assert!(
        Vec::<WorktreeRegistration>::try_from(&source)
            .unwrap()
            .iter()
            .all(|row| row.branch.as_deref() != Some("feature"))
    );
}

#[test]
fn project_activation_notifies_only_git_pages_in_the_tab() {
    let project = TempDir::new("vmux-layout-context").unwrap();
    let managed_root = TempDir::new("vmux-layout-context").unwrap();
    let mut app = App::new();
    app.world_mut().spawn((
        Name::new("Managed worktree root"),
        ManagedWorktreeRoot(managed_root.path().to_path_buf()),
    ));
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        ecs_time::TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_ecs::UiIpcPlugin,
        worktree::JobsPlugin,
        crate::worktree::CheckoutPlugin,
        PageContextPlugin,
    ))
    .init_resource::<WorkspaceWrites>()
    .add_observer(capture_workspace);
    let tab = app.world_mut().spawn(Tab::default()).id();
    let requester = app
        .world_mut()
        .spawn((
            ChildOf(tab),
            PageMetadata {
                url: "vmux://projects/".to_string(),
                ..Default::default()
            },
        ))
        .id();
    let git = app
        .world_mut()
        .spawn((
            ChildOf(tab),
            PageMetadata {
                url: "git://tmp/repo".to_string(),
                ..Default::default()
            },
        ))
        .id();
    app.world_mut().spawn((
        ChildOf(tab),
        PageMetadata {
            url: "vmux://sessions/".to_string(),
            ..Default::default()
        },
    ));

    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: requester,
        payload: ProjectActivateRequest {
            path: project.path().to_string_lossy().into_owned(),
            branch: String::new(),
            checkout: String::new(),
            pane_id: None,
        },
    });
    let deadline = Instant::now() + Duration::from_secs(2);
    while app.world().resource::<WorkspaceWrites>().0.is_empty() {
        app.update();
        assert!(Instant::now() < deadline);
        thread::yield_now();
    }

    assert_eq!(app.world().resource::<WorkspaceWrites>().0, vec![git]);
}

#[test]
fn branch_checkout_preserves_nested_project_directory() {
    let repository = TempDir::new("vmux-layout-context").unwrap();
    let nested = repository.path().join("crates/app");
    fs::create_dir_all(&nested).unwrap();
    fs::write(nested.join("main.rs"), "fn main() {}\n").unwrap();
    let source = CheckoutInfo::try_from(InitCheckout(repository.path())).unwrap();
    <()>::try_from(InitialSnapshot(&source, "Initialize")).unwrap();
    let worktrees = TempDir::new("vmux-layout-context").unwrap();
    let checkout = worktrees.path().join("feature");
    WorktreeInfo::try_from((&source, checkout.as_path(), "feature", "HEAD")).unwrap();
    let managed_root = TempDir::new("vmux-layout-context").unwrap();

    let mut probe = WorkspaceProbe::new(managed_root.path());
    probe.request(
        &nested,
        "feature",
        checkout.join("crates/app").to_str().unwrap(),
    );
    probe.settle();
    let selection = probe.app.world().get::<TabWorkspace>(probe.tab).unwrap();
    let metadata = probe.app.world().get::<TabWorktree>(probe.tab).unwrap();
    let startup = probe
        .app
        .world()
        .get::<Tab>(probe.tab)
        .unwrap()
        .startup_dir
        .as_deref()
        .unwrap();
    let expected_project = nested.canonicalize().unwrap();
    let expected_checkout = checkout.join("crates/app").canonicalize().unwrap();
    assert_eq!(selection.project_dir, expected_project.to_string_lossy());
    assert_eq!(startup, expected_checkout.to_string_lossy());
    assert_eq!(
        metadata.repo_root,
        repository.path().canonicalize().unwrap().to_string_lossy()
    );
    assert_eq!(
        metadata.checkout_dir,
        checkout.canonicalize().unwrap().to_string_lossy()
    );
    assert_eq!(metadata.branch, "feature");
}

#[test]
fn branch_checkout_rejects_stale_checkout_ownership() {
    let repository = TempDir::new("vmux-layout-context").unwrap();
    fs::write(repository.path().join("README.md"), "vmux\n").unwrap();
    let source = CheckoutInfo::try_from(InitCheckout(repository.path())).unwrap();
    <()>::try_from(InitialSnapshot(&source, "Initialize")).unwrap();
    let worktrees = TempDir::new("vmux-layout-context").unwrap();
    let checkout = worktrees.path().join("feature");
    WorktreeInfo::try_from((&source, checkout.as_path(), "feature", "HEAD")).unwrap();
    let managed_root = TempDir::new("vmux-layout-context").unwrap();

    let mut probe = WorkspaceProbe::new(managed_root.path());
    probe.request(repository.path(), "other", checkout.to_str().unwrap());
    probe.settle();
    let mut errors = probe.app.world_mut().query::<&OperationError>();
    let error = errors.iter(probe.app.world()).next().unwrap().0.as_str();
    assert!(error.contains("no longer checked out"));
}

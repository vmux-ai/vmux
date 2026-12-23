use super::dialog::{FolderPicked, InitializeGitRequested, InitializeGitTask, InitializePrompt};
use super::*;
use std::path::Path;
use vmux_ecs::{Operation, OperationPlugin, OperationTarget, OperationTargetRevision, UiEvent};
use vmux_layout::worktree::{PreparedCheckout, SelectBranchCheckout};

#[derive(Resource, Default)]
struct Published(CommandBarWorkspaceSelection);

impl Published {
    fn record(trigger: On<UiStateWrite<CommandBarUiState>>, mut published: ResMut<Self>) {
        if let Some(selection) = &trigger.event().update.workspace_selection {
            published.0 = selection.clone();
        }
    }
}

struct Composers {
    app: App,
    tab: Entity,
    first: Entity,
    second: Entity,
    original: tempfile::TempDir,
    other: tempfile::TempDir,
}

impl Composers {
    fn new() -> Self {
        let original = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_ecs::time::TimePlugin,
            OperationPlugin,
            vmux_layout::worktree::JobsPlugin,
            CheckoutPlugin,
            WorkspacePlugin,
        ))
        .insert_resource(ManagedWorktreeRoot(other.path().join("worktrees")))
        .init_resource::<Published>()
        .add_observer(Published::record);
        let tab = app
            .world_mut()
            .spawn(Tab {
                startup_dir: Some(original.path().to_string_lossy().into_owned()),
                ..Default::default()
            })
            .id();
        let first = app
            .world_mut()
            .spawn((
                HostsLauncher,
                ChildOf(tab),
                PageMetadata {
                    url: crate::StartPlugin::url().into(),
                    ..Default::default()
                },
            ))
            .id();
        let second = app
            .world_mut()
            .spawn((
                HostsLauncher,
                ChildOf(tab),
                PageMetadata {
                    url: crate::StartPlugin::url().into(),
                    ..Default::default()
                },
            ))
            .id();
        app.update();
        Self {
            app,
            tab,
            first,
            second,
            original,
            other,
        }
    }

    fn choose(&mut self, page: Entity, path: &Path) {
        self.app.world_mut().trigger(UiEvent {
            page,
            payload: StartGoToBranch {
                project: path.to_string_lossy().into_owned(),
                ..Default::default()
            },
        });
        self.app.update();
    }

    fn cwd(&self, page: Entity) -> &Path {
        Path::new(
            &self
                .app
                .world()
                .get::<CommandBarWorkDirectory>(page)
                .unwrap()
                .0,
        )
    }

    fn git(&self, args: &[&str]) {
        let output = std::process::Command::new("git")
            .args(args)
            .current_dir(self.original.path())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn settle(&mut self, page: Entity) {
        self.app.update();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while self.app.world().get::<Selection>(page).is_some() {
            assert!(
                std::time::Instant::now() < deadline,
                "branch selection did not finish"
            );
            self.app.update();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
}

#[test]
fn failed_workspace_selection_blocks_only_its_page_until_a_valid_choice() {
    let mut composers = Composers::new();
    let original = composers.cwd(composers.first).to_path_buf();
    let missing = composers.other.path().join("missing");
    composers.choose(composers.first, &missing);
    assert_eq!(composers.cwd(composers.first), original);
    assert!(
        vmux_ecs::WorkspaceSelectionStateOps(
            *composers
                .app
                .world()
                .get::<WorkspaceSelectionState>(composers.first)
                .unwrap()
        )
        .blocks()
    );
    assert!(
        composers
            .app
            .world()
            .get::<WorkspaceSelectionState>(composers.second)
            .is_none()
    );
    assert!(
        !composers
            .app
            .world()
            .resource::<Published>()
            .0
            .error
            .is_empty()
    );
    let other = composers.other.path().to_path_buf();
    composers.choose(composers.first, &other);
    assert!(
        !vmux_ecs::WorkspaceSelectionStateOps(
            *composers
                .app
                .world()
                .get::<WorkspaceSelectionState>(composers.first)
                .unwrap()
        )
        .blocks()
    );
    assert_eq!(
        composers.cwd(composers.first),
        other.canonicalize().unwrap()
    );
    assert!(
        composers
            .app
            .world()
            .resource::<Published>()
            .0
            .error
            .is_empty()
    );
}

#[test]
fn choosing_a_project_changes_only_that_composer_and_preserves_the_tab_default() {
    let mut composers = Composers::new();
    let other = composers.other.path().to_path_buf();
    composers.choose(composers.first, &other);
    assert_eq!(
        composers.cwd(composers.first),
        other.canonicalize().unwrap()
    );
    assert_eq!(composers.cwd(composers.second), composers.original.path());
    assert_eq!(
        composers
            .app
            .world()
            .get::<Tab>(composers.tab)
            .unwrap()
            .startup_dir,
        Some(composers.original.path().to_string_lossy().into_owned())
    );
    composers
        .app
        .world_mut()
        .get_mut::<Tab>(composers.tab)
        .unwrap()
        .startup_dir = Some(other.to_string_lossy().into_owned());
    composers.app.update();
    assert_eq!(composers.cwd(composers.second), composers.original.path());
}

#[test]
fn leaving_start_releases_the_pin_and_a_new_composer_inherits_its_panes_directory() {
    let mut composers = Composers::new();
    composers
        .app
        .world_mut()
        .get_mut::<PageMetadata>(composers.first)
        .unwrap()
        .url = "vmux://sessions/existing".into();
    composers.app.update();
    assert!(
        composers
            .app
            .world()
            .get::<CommandBarWorkDirectory>(composers.first)
            .is_none()
    );
    let other = composers.other.path().to_path_buf();
    composers
        .app
        .world_mut()
        .entity_mut(composers.tab)
        .insert(CommandBarWorkDirectory(
            other.to_string_lossy().into_owned(),
        ));
    composers
        .app
        .world_mut()
        .get_mut::<PageMetadata>(composers.first)
        .unwrap()
        .url = crate::StartPlugin::url().into();
    composers.app.update();
    assert_eq!(composers.cwd(composers.first), other);
    assert_eq!(composers.cwd(composers.second), composers.original.path());
}

#[test]
fn a_pending_worktree_lease_suspends_the_launcher_io_task_until_ready() {
    let mut composers = Composers::new();
    composers.git(&["init", "-q", "-b", "main"]);
    composers.git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.com",
        "commit",
        "--allow-empty",
        "--no-gpg-sign",
        "-qm",
        "Initial",
    ]);
    composers.git(&["branch", "held"]);
    let root = composers
        .app
        .world()
        .resource::<ManagedWorktreeRoot>()
        .0
        .clone();
    std::fs::create_dir_all(&root).unwrap();
    let root = root.join("..").join("worktrees");
    composers
        .app
        .insert_resource(ManagedWorktreeRoot(root.clone()));
    let target = composers.app.world_mut().spawn_empty().id();
    let held = composers
        .app
        .world_mut()
        .spawn((
            Name::new("Held branch checkout"),
            Operation::bundle("held.checkout").unwrap(),
            OperationTarget::new(target),
            OperationTargetRevision(1),
        ))
        .id();
    composers
        .app
        .world_mut()
        .write_message(SelectBranchCheckout {
            operation: held,
            directory: composers.original.path().to_path_buf(),
            managed_root: root.clone(),
            branch: "held".into(),
        });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while composers
        .app
        .world()
        .get::<PreparedCheckout>(held)
        .is_none()
    {
        composers.app.update();
        assert!(
            std::time::Instant::now() < deadline,
            "held checkout was not prepared"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let repository = vmux_git::worktree::CheckoutInfo::try_from(composers.original.path()).unwrap();
    let checkout = repository
        .worktree_registrations()
        .unwrap()
        .into_iter()
        .find(|registration| registration.branch.as_deref() == Some("held"))
        .unwrap()
        .path;
    let checkout_path = checkout.to_str().unwrap();
    composers.git(&["worktree", "remove", "--force", checkout_path]);
    composers.app.world_mut().trigger(UiEvent {
        page: composers.first,
        payload: StartGoToBranch {
            project: composers.original.path().to_string_lossy().into_owned(),
            branch: "held".into(),
            checkout: String::new(),
        },
    });
    for _ in 0..30 {
        composers.app.update();
        assert!(
            composers
                .app
                .world()
                .get::<WorkspaceSelectionState>(composers.first)
                .is_some_and(
                    |state| vmux_ecs::launcher::WorkspaceSelectionStateOps(*state).blocks()
                )
        );
        assert_eq!(composers.cwd(composers.first), composers.original.path());
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    composers
        .app
        .world_mut()
        .write_message(CancelCheckout { operation: held });
    composers.settle(composers.first);
    assert_eq!(composers.cwd(composers.first), checkout);
    assert_eq!(composers.cwd(composers.second), composers.original.path());
}

#[test]
fn an_unheld_branch_prepares_a_checkout_without_changing_the_other_composer() {
    let mut composers = Composers::new();
    composers.git(&["init", "-q", "-b", "main"]);
    composers.git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.com",
        "commit",
        "--allow-empty",
        "--no-gpg-sign",
        "-qm",
        "Initial",
    ]);
    composers.git(&["branch", "feature/selected"]);
    composers.app.world_mut().trigger(UiEvent {
        page: composers.first,
        payload: StartGoToBranch {
            project: composers.original.path().to_string_lossy().into_owned(),
            branch: "feature/selected".into(),
            checkout: String::new(),
        },
    });
    composers.settle(composers.first);
    let published = &composers.app.world().resource::<Published>().0;
    assert!(!published.pending);
    assert!(published.error.is_empty(), "{}", published.error);
    let selected =
        vmux_git::worktree::CheckoutInfo::try_from(composers.cwd(composers.first)).unwrap();
    assert_eq!(selected.head_ref().unwrap(), "feature/selected");
    let original = vmux_git::worktree::CheckoutInfo::try_from(composers.original.path()).unwrap();
    assert_eq!(selected.common_dir, original.common_dir);
    assert_eq!(original.head_ref().unwrap(), "main");
    assert_eq!(composers.cwd(composers.second), composers.original.path());
}

#[test]
fn composer_directories_never_make_transient_pages_persistent() {
    let mut composers = Composers::new();
    let selected = composers.other.path().to_path_buf();
    composers.choose(composers.first, &selected);
    for page in [composers.first, composers.second] {
        assert!(
            composers
                .app
                .world()
                .get::<CommandBarWorkDirectory>(page)
                .is_some()
        );
        assert!(
            !composers
                .app
                .world()
                .entity(page)
                .contains::<moonshine_save::prelude::Save>()
        );
        assert!(composers.app.world().get::<Cwd>(page).is_none());
    }
}

#[test]
fn prewarmed_pages_bind_only_after_they_are_attached_to_a_tab() {
    let mut composers = Composers::new();
    let pool = composers.app.world_mut().spawn_empty().id();
    let page = composers
        .app
        .world_mut()
        .spawn((
            HostsLauncher,
            ChildOf(pool),
            PageMetadata {
                url: crate::StartPlugin::url().into(),
                ..Default::default()
            },
        ))
        .id();
    composers.app.update();
    assert!(
        composers
            .app
            .world()
            .get::<CommandBarWorkDirectory>(page)
            .is_none()
    );
    assert!(
        !composers
            .app
            .world()
            .entity(page)
            .contains::<moonshine_save::prelude::Save>()
    );
    composers
        .app
        .world_mut()
        .entity_mut(page)
        .insert(ChildOf(composers.tab));
    composers.app.update();
    assert_eq!(composers.cwd(page), composers.original.path());
    assert!(
        !composers
            .app
            .world()
            .entity(page)
            .contains::<moonshine_save::prelude::Save>()
    );
}

#[test]
fn folder_picked_refuses_stale_and_navigated_pages_without_mutating_workspace() {
    let mut composers = Composers::new();
    composers.app.update();
    let uninitialized = tempfile::tempdir().unwrap();
    composers
        .app
        .world_mut()
        .entity_mut(composers.first)
        .insert(PickerRevision(2));

    composers.app.world_mut().trigger(FolderPicked {
        webview: composers.first,
        revision: 1,
        path: uninitialized.path().to_path_buf(),
    });
    composers.app.update();
    assert_eq!(
        composers
            .app
            .world_mut()
            .query::<&InitializePrompt>()
            .iter(composers.app.world())
            .count(),
        0
    );
    assert_eq!(composers.cwd(composers.first), composers.original.path());
    assert!(!uninitialized.path().join(".git").exists());

    composers
        .app
        .world_mut()
        .get_mut::<PageMetadata>(composers.first)
        .unwrap()
        .url = "vmux://sessions/other".into();
    composers.app.world_mut().trigger(FolderPicked {
        webview: composers.first,
        revision: 2,
        path: uninitialized.path().to_path_buf(),
    });
    composers.app.update();
    assert_eq!(
        composers
            .app
            .world_mut()
            .query::<&InitializePrompt>()
            .iter(composers.app.world())
            .count(),
        0
    );
}

#[test]
fn confirmed_git_initialization_runs_asynchronously_and_selects_directory() {
    let mut composers = Composers::new();
    composers.app.update();
    let target = tempfile::tempdir().unwrap();
    composers
        .app
        .world_mut()
        .entity_mut(composers.first)
        .insert(PickerRevision(1));

    composers.app.world_mut().trigger(InitializeGitRequested {
        webview: composers.first,
        revision: 1,
        path: target.path().to_path_buf(),
    });
    composers.app.world_mut().flush();
    assert_eq!(
        composers
            .app
            .world_mut()
            .query::<&InitializeGitTask>()
            .iter(composers.app.world())
            .count(),
        1
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while composers
        .app
        .world_mut()
        .query::<&InitializeGitTask>()
        .iter(composers.app.world())
        .count()
        > 0
    {
        composers.app.update();
        assert!(
            std::time::Instant::now() < deadline,
            "async git initialization never completed"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    composers.app.update();

    assert!(target.path().join(".git").exists());
    assert_eq!(
        composers.cwd(composers.first),
        target.path().canonicalize().unwrap()
    );
    let published = &composers.app.world().resource::<Published>().0;
    assert!(!published.pending);
    assert!(published.error.is_empty(), "{}", published.error);
}

#[test]
fn superseded_git_initialization_drains_without_overwriting_newer_selection() {
    let mut composers = Composers::new();
    composers.app.update();
    let stale = tempfile::tempdir().unwrap();
    let newer = composers.other.path().to_path_buf();
    composers
        .app
        .world_mut()
        .entity_mut(composers.first)
        .insert(PickerRevision(1));

    composers.app.world_mut().trigger(InitializeGitRequested {
        webview: composers.first,
        revision: 1,
        path: stale.path().to_path_buf(),
    });
    composers.app.world_mut().flush();
    assert_eq!(
        composers
            .app
            .world_mut()
            .query::<&InitializeGitTask>()
            .iter(composers.app.world())
            .count(),
        1
    );
    composers.choose(composers.first, &newer);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while composers
        .app
        .world_mut()
        .query::<&InitializeGitTask>()
        .iter(composers.app.world())
        .count()
        > 0
    {
        composers.app.update();
        assert!(
            std::time::Instant::now() < deadline,
            "superseded git initialization task never drained"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    composers.app.update();

    assert_eq!(
        composers.cwd(composers.first),
        newer.canonicalize().unwrap()
    );
}

#[test]
fn failed_git_initialization_surfaces_error_without_selecting_directory() {
    let mut composers = Composers::new();
    composers.app.update();
    let missing = composers.other.path().join("missing-directory");
    composers
        .app
        .world_mut()
        .entity_mut(composers.first)
        .insert(PickerRevision(1));

    composers.app.world_mut().trigger(InitializeGitRequested {
        webview: composers.first,
        revision: 1,
        path: missing,
    });
    composers.app.world_mut().flush();
    assert_eq!(
        composers
            .app
            .world_mut()
            .query::<&InitializeGitTask>()
            .iter(composers.app.world())
            .count(),
        1
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while composers
        .app
        .world_mut()
        .query::<&InitializeGitTask>()
        .iter(composers.app.world())
        .count()
        > 0
    {
        composers.app.update();
        assert!(
            std::time::Instant::now() < deadline,
            "failed git initialization task never settled"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    composers.app.update();

    let published = &composers.app.world().resource::<Published>().0;
    assert!(!published.pending);
    assert!(!published.error.is_empty());
    assert_eq!(composers.cwd(composers.first), composers.original.path());
}

#[test]
fn failed_or_despawned_launcher_checkout_clears_pending_selection() {
    let mut composers = Composers::new();
    composers.app.update();
    let checkout_op = composers
        .app
        .world_mut()
        .spawn((
            LauncherCheckout,
            Operation::bundle("launcher.checkout").unwrap(),
            vmux_ecs::OperationRetained,
        ))
        .id();
    composers
        .app
        .world_mut()
        .entity_mut(checkout_op)
        .insert(vmux_ecs::OperationState::Failed);
    composers
        .app
        .world_mut()
        .entity_mut(composers.first)
        .insert((
            Selection {
                operation: checkout_op,
            },
            WorkspaceSelectionState::Pending,
        ));

    composers.app.update();

    assert!(
        composers
            .app
            .world()
            .get::<Selection>(composers.first)
            .is_none()
    );
    assert_eq!(
        composers
            .app
            .world()
            .get::<WorkspaceSelectionState>(composers.first),
        Some(&WorkspaceSelectionState::Failed)
    );
    assert!(
        composers
            .app
            .world()
            .get::<vmux_ecs::OperationRetained>(checkout_op)
            .is_none()
    );
}

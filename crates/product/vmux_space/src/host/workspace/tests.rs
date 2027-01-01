use std::fs;
use std::path::Path;
use std::process;

use bevy_ecs::prelude::*;
use vmux_api::protocol::ClientMessage;
use vmux_contract::layout::tab::{Tab, TabWorkspace, TabWorktree};
use vmux_contract::session::event::ChatChoiceSelected;
use vmux_contract::session::surface::{PendingAgentChoice, SessionView};
use vmux_contract::session::{Session, SessionId};
use vmux_ecs::{Cwd, EntityTarget, OperationBundle, ProcessAnchor, ProcessId};
use vmux_git::worktree::{CheckoutInfo, WorktreeInfo};
use vmux_test::TempDir;
use vmux_ui::i18n::{Locale, LocalizedText};
use vmux_window::dialog::FolderPickOutcome;

use super::selection::InitializeGitAgentChoice;
use super::*;

struct TestRepository(TempDir);

impl TestRepository {
    fn new() -> Self {
        let repo = TempDir::new("vmux-space-repo").unwrap();
        let git = |args: &[&str]| {
            let status = process::Command::new("git")
                .current_dir(repo.path())
                .args(args)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_SYSTEM", "/dev/null")
                .env_remove("GIT_DIR")
                .env_remove("GIT_WORK_TREE")
                .status()
                .unwrap();
            assert!(status.success(), "git {args:?} failed");
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["config", "user.email", "t@example.com"]);
        git(&["config", "user.name", "Test"]);
        git(&["config", "commit.gpgsign", "false"]);
        fs::write(repo.path().join("seed.txt"), "seed\n").unwrap();
        git(&["add", "seed.txt"]);
        git(&["commit", "-qm", "init"]);
        Self(repo)
    }

    fn path(&self) -> &Path {
        self.0.path()
    }
}

#[test]
fn workspace_selection_continuations_resume_original_request() {
    let ready = String::from(super::selection::SelectionContinuation(
        Some(Path::new("/repo/dashboard")),
        true,
        "",
    ));
    let plain = String::from(super::selection::SelectionContinuation(
        Some(Path::new("/tmp/demo")),
        false,
        "",
    ));
    let cancelled = String::from(super::selection::SelectionContinuation(
        None,
        false,
        "The user cancelled project selection",
    ));

    assert!(ready.contains("same conversation"));
    assert!(ready.contains("Git project /repo/dashboard is ready"));
    assert!(ready.contains("Immediately before the first edit"));
    assert!(ready.contains("create_worktree"));
    assert!(plain.contains("Project /tmp/demo is ready without Git"));
    assert!(plain.contains("Do not call create_worktree"));
    assert!(cancelled.contains("Do not retry automatically"));
}

#[test]
fn initialize_git_choice_uses_new_project_root_directly() {
    let workspace = TempDir::new("vmux-space-ws-init").unwrap();
    let workspace_path = workspace.path().canonicalize().unwrap();
    let mut app = App::new();
    app.add_plugins(WorkspaceAgentPlugin);
    let session = app.world_mut().spawn_empty().id();
    let tab = app
        .world_mut()
        .spawn(Tab {
            name: "Project".into(),
            startup_dir: Some(workspace_path.to_string_lossy().into_owned()),
        })
        .id();
    let webview = app
        .world_mut()
        .spawn((
            PendingAgentChoice {
                session_entity: session,
                question: String::from(LocalizedText(
                    &Locale::from("en-US"),
                    InitializeGitAgentChoice::QUESTION_ID,
                )),
                options: InitializeGitAgentChoice::OPTION_IDS
                    .into_iter()
                    .map(|id| String::from(LocalizedText(&Locale::from("en-US"), id)))
                    .collect(),
            },
            InitializeGitAgentChoice {
                tab_entity: tab,
                workspace: workspace_path.clone(),
            },
        ))
        .id();

    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: webview,
        payload: ChatChoiceSelected { index: 0 },
    });
    app.update();

    assert!(workspace_path.join(".git").is_dir());
    assert!(app.world().get::<RepositoryNeedsWorktree>(tab).is_none());
    let continuations = app
        .world_mut()
        .resource_mut::<Messages<AgentContinuationRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(continuations.len(), 1);
    assert_eq!(continuations[0].session, session);
    assert!(
        continuations[0]
            .context
            .contains("Do not call create_worktree")
    );
}

#[test]
fn worktree_activation_rebinds_existing_acp_session_without_replacing_view() {
    let repo = TestRepository::new();
    let project_dir = repo.path().canonicalize().unwrap();
    let managed_root = TempDir::new("vmux-space-ws-managed").unwrap();
    let native = CheckoutInfo::try_from(project_dir.as_path()).unwrap();
    let path = managed_root.path().join("workspace-test");
    WorktreeInfo::try_from((&native, path.as_path(), "feature/fun-terminal", "HEAD")).unwrap();
    let execution_dir = path.canonicalize().unwrap();
    let anchor = ProcessId::default();
    let projects_dir = TempDir::new("vmux-space-ws-projects").unwrap();
    let projects = projects_dir.path().to_path_buf();
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_time::TimePlugin,
        WorkspaceAgentPlugin,
    ));
    let tab = app
        .world_mut()
        .spawn((
            Tab {
                name: "Tab 1".into(),
                startup_dir: None,
            },
            PendingProject(project_dir.clone()),
        ))
        .id();
    let pane = app.world_mut().spawn(ChildOf(tab)).id();
    let session = app
        .world_mut()
        .spawn((
            Session,
            SessionId("routing-session".into()),
            Cwd(projects.clone()),
            ProcessAnchor(anchor),
        ))
        .id();
    let stack = app
        .world_mut()
        .spawn((EntityTarget::<Session>::new(session), ChildOf(pane)))
        .id();
    let view = app
        .world_mut()
        .spawn((SessionView, anchor, ChildOf(stack)))
        .id();

    app.world_mut().spawn((
        OperationBundle::named("space.workspace_accept").running(),
        PendingWorkspacePicker {
            tab_entity: tab,
            agent_entity: view,
            session_entity: session,
        },
        FolderPickOutcome(Some(execution_dir.clone())),
    ));
    app.update();

    let rebind = app
        .world_mut()
        .resource_mut::<Messages<ServiceRequest>>()
        .drain()
        .map(|req| req.0)
        .next()
        .unwrap();

    let tab_state = app.world().get::<Tab>(tab).unwrap();
    assert_eq!(
        tab_state.startup_dir.as_deref(),
        Some(execution_dir.to_string_lossy().as_ref())
    );
    assert_eq!(
        app.world().get::<TabWorkspace>(tab).unwrap().project_dir,
        execution_dir.to_string_lossy()
    );
    assert!(app.world().get::<PendingProject>(tab).is_none());
    assert_eq!(
        app.world().get::<SessionId>(session).unwrap().0,
        "routing-session"
    );
    assert_eq!(app.world().get::<ProcessAnchor>(session).unwrap().0, anchor);
    assert_eq!(app.world().get::<Cwd>(session).unwrap().0, execution_dir);
    assert_eq!(app.world().get::<ChildOf>(view).unwrap().parent(), stack);
    assert!(app.world().get::<SessionView>(view).is_some());
    assert!(matches!(
        rebind,
        ClientMessage::RebindAcpWorkspace { sid, cwd }
            if sid == "routing-session" && cwd == execution_dir.to_string_lossy()
    ));
}

#[test]
fn selected_workspace_binds_repository_without_eager_worktree_creation() {
    let repo = TestRepository::new();
    let project_dir = repo.path().canonicalize().unwrap();
    let external_root = TempDir::new("vmux-space-ws-ext").unwrap();
    let external = external_root.path().join("existing");
    let checkout = CheckoutInfo::try_from(project_dir.as_path()).unwrap();
    WorktreeInfo::try_from((&checkout, external.as_path(), "feature/existing", "main")).unwrap();
    let external = external.canonicalize().unwrap();
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_time::TimePlugin,
        WorkspaceAgentPlugin,
    ));

    let linked_tab = app
        .world_mut()
        .spawn(Tab {
            name: "Existing".into(),
            startup_dir: None,
        })
        .id();
    let linked_agent = app.world_mut().spawn(ChildOf(linked_tab)).id();
    let linked_session = app.world_mut().spawn_empty().id();
    app.world_mut().spawn((
        OperationBundle::named("space.workspace_accept").running(),
        PendingWorkspacePicker {
            tab_entity: linked_tab,
            agent_entity: linked_agent,
            session_entity: linked_session,
        },
        FolderPickOutcome(Some(external.clone())),
    ));
    app.update();

    assert_eq!(
        app.world()
            .get::<Tab>(linked_tab)
            .unwrap()
            .startup_dir
            .as_deref(),
        Some(external.to_string_lossy().as_ref())
    );
    assert!(app.world().get::<TabWorktree>(linked_tab).is_none());
    assert!(
        app.world()
            .get::<RepositoryNeedsWorktree>(linked_tab)
            .is_none()
    );
    assert_eq!(
        app.world()
            .get::<TabWorkspace>(linked_tab)
            .unwrap()
            .project_dir,
        external.to_string_lossy()
    );
    assert_eq!(
        Vec::<std::path::PathBuf>::try_from(&checkout)
            .unwrap()
            .len(),
        2
    );

    let managed_tab = app
        .world_mut()
        .spawn(Tab {
            name: "Managed".into(),
            startup_dir: None,
        })
        .id();
    let managed_agent = app.world_mut().spawn(ChildOf(managed_tab)).id();
    let managed_session = app.world_mut().spawn_empty().id();
    app.world_mut().spawn((
        OperationBundle::named("space.workspace_accept").running(),
        PendingWorkspacePicker {
            tab_entity: managed_tab,
            agent_entity: managed_agent,
            session_entity: managed_session,
        },
        FolderPickOutcome(Some(project_dir.clone())),
    ));
    app.update();

    assert_eq!(
        app.world()
            .get::<Tab>(managed_tab)
            .unwrap()
            .startup_dir
            .as_deref(),
        Some(project_dir.to_string_lossy().as_ref())
    );
    assert!(app.world().get::<TabWorktree>(managed_tab).is_none());
    assert!(
        app.world()
            .get::<RepositoryNeedsWorktree>(managed_tab)
            .is_some()
    );
    assert_eq!(
        app.world()
            .get::<TabWorkspace>(managed_tab)
            .unwrap()
            .project_dir,
        project_dir.to_string_lossy()
    );
    assert_eq!(
        Vec::<std::path::PathBuf>::try_from(&checkout)
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn selected_workspace_binds_non_git_directory_without_worktree() {
    let directory = TempDir::new("vmux-space-ws-nongit").unwrap();
    let selected = directory.path().canonicalize().unwrap();
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_time::TimePlugin,
        WorkspaceAgentPlugin,
    ));
    let tab = app
        .world_mut()
        .spawn(Tab {
            name: "Create".into(),
            startup_dir: None,
        })
        .id();
    let agent = app.world_mut().spawn(ChildOf(tab)).id();
    let session = app.world_mut().spawn_empty().id();
    app.world_mut().spawn((
        OperationBundle::named("space.workspace_accept").running(),
        PendingWorkspacePicker {
            tab_entity: tab,
            agent_entity: agent,
            session_entity: session,
        },
        FolderPickOutcome(Some(selected.clone())),
    ));
    app.update();

    assert_eq!(
        app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
        Some(selected.to_string_lossy().as_ref())
    );
    assert_eq!(
        app.world().get::<TabWorkspace>(tab).unwrap().project_dir,
        selected.to_string_lossy()
    );
    assert!(app.world().get::<RepositoryNeedsWorktree>(tab).is_none());
    let continuations = app
        .world_mut()
        .resource_mut::<Messages<AgentContinuationRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(continuations.len(), 1);
    assert!(continuations[0].context.contains("ready without Git"));
}

#[test]
fn worktree_candidates_resolve_known_path_and_offer_create_when_ambiguous() {
    let repo = TestRepository::new();
    let project_dir = repo.path().canonicalize().unwrap();
    let roots = TempDir::new("vmux-space-ws-cand").unwrap();
    let first = roots.path().join("first");
    let second = roots.path().join("second");
    let checkout = CheckoutInfo::try_from(project_dir.as_path()).unwrap();
    WorktreeInfo::try_from((&checkout, first.as_path(), "feature/first", "main")).unwrap();
    WorktreeInfo::try_from((&checkout, second.as_path(), "feature/second", "main")).unwrap();

    let candidates = ExistingWorktreeCandidates::try_from(project_dir.as_path()).unwrap();
    let resolved =
        ExistingWorktreeCandidate::try_from((project_dir.as_path(), first.as_path())).unwrap();

    assert_eq!(candidates.0.len(), 2);
    let message = Option::<ExistingWorktreeCandidate>::try_from(candidates).unwrap_err();
    assert_eq!(resolved.branch, "feature/first");
    assert!(message.contains("1. Create new worktree"));
    assert!(message.contains("feature/first"));
    assert!(message.contains("feature/second"));
    assert!(message.contains("create=true"));
}

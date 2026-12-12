use std::env;
use std::path::PathBuf;
use vmux_ecs::cli::CliInvocationOps;

use bevy_app::{App, AppExit};
use vmux_api::{BinEvent, PageReady};
use vmux_ecs::cli::{CliInvocation, CliResult};
use vmux_ecs::{PagePresented, UiReceiveRaw, UiSurface};
use vmux_git::event::{
    GitAmendRequest, GitBranchCollectionSelectRequest, GitBranchDiffSelectRequest,
    GitBranchDraftRequest, GitBranchFileSelectRequest, GitBranchFilesNextRequest,
    GitBranchFilesRetryRequest, GitBranchPromptCloseRequest, GitBranchPromptOpenRequest,
    GitBranchSelectRequest, GitBranchSubmitRequest, GitCatalogNextRequest,
    GitCheckoutCommitRequest, GitCherryPickRequest, GitCommitDraftRequest, GitCommitRequest,
    GitCommitSelectRequest, GitCommitSubmitRequest, GitConfigEditRequest, GitCreateBranchRequest,
    GitDeleteBranchRequest, GitDiffNextRequest, GitDiffRetryRequest, GitDiffRevealRequest,
    GitDiffSeekRequest, GitDirectoryActivateRequest, GitDirectoryAscendRequest,
    GitDirectoryDescendRequest, GitDirectoryNextRequest, GitDirectoryOpenRequest,
    GitDirectoryParentRequest, GitDirectoryPreviousRequest, GitDirectorySelectRequest,
    GitDirectoryToggleHiddenRequest, GitDiscardFileRequest, GitDiscardRequest,
    GitFastForwardRequest, GitFetchRequest, GitFileSelectRequest, GitHunkRequest, GitKeyRequest,
    GitMergeRequest, GitPanelSelectRequest, GitPullRequest, GitPushRequest, GitRebaseRequest,
    GitRepositoryRequest, GitRevertRequest, GitShortcutHelpRequest, GitStageAllRequest,
    GitStageRequest, GitStashDropRequest, GitStashPopRequest, GitStashPushRequest,
    GitStashSelectRequest, GitUnstageRequest, GitUpdateCheckRequest, RepositorySummaryRequest,
    RepositorySummaryUiState,
};
use vmux_git::state::{GitPanel, GitUiState};
use vmux_git::{GitTuiPlugin, GitUrl};
use vmux_tui_dom::{TerminalOptions, TuiPage, TuiPageRegistration, TuiPlugin, TuiRunner};

use crate::service::ServiceBridgePlugin;
use crate::start_tui::{
    SESSIONS_PAGE_URL, START_PAGE_URL, START_PERMISSIONS, StartInitRequest, StartTuiPlugin,
};
use crate::workspace_tui::{
    CONTAINERS_PAGE_URL, ContainersTuiInitRequest, EDITOR_PAGE_URL, EditorTuiInitRequest,
    FILE_PAGE_PREFIX, KNOWLEDGE_PAGE_URL, KnowledgeTuiInitRequest, TASKS_PAGE_URL,
    TasksTuiInitRequest, WORKFLOWS_PAGE_URL, WORKSPACE_PAGE_PERMISSIONS, WorkflowsTuiInitRequest,
    WorkspacePagesTuiPlugin,
};

const GIT_PERMISSIONS: &[&str] = &[
    PageReady::PERMISSION,
    GitUiState::PERMISSION,
    RepositorySummaryUiState::PERMISSION,
    RepositorySummaryRequest::PERMISSION,
    vmux_api::page_location::PageLocationRequest::PERMISSION,
    vmux_api::page_location::PageLocationUiState::PERMISSION,
    vmux_api::address::PageAddressPublish::PERMISSION,
    vmux_api::address::PageAddressRequest::PERMISSION,
    vmux_api::address::PageAddressUiState::PERMISSION,
    GitKeyRequest::PERMISSION,
    GitPanelSelectRequest::PERMISSION,
    GitShortcutHelpRequest::PERMISSION,
    GitFileSelectRequest::PERMISSION,
    GitBranchFileSelectRequest::PERMISSION,
    GitBranchFilesNextRequest::PERMISSION,
    GitBranchFilesRetryRequest::PERMISSION,
    GitCatalogNextRequest::PERMISSION,
    GitDiffRevealRequest::PERMISSION,
    GitDiffNextRequest::PERMISSION,
    GitDiffSeekRequest::PERMISSION,
    GitDiffRetryRequest::PERMISSION,
    GitBranchCollectionSelectRequest::PERMISSION,
    GitBranchSelectRequest::PERMISSION,
    GitBranchDiffSelectRequest::PERMISSION,
    GitCommitSelectRequest::PERMISSION,
    GitStashSelectRequest::PERMISSION,
    GitDiscardFileRequest::PERMISSION,
    GitBranchPromptOpenRequest::PERMISSION,
    GitBranchPromptCloseRequest::PERMISSION,
    GitBranchDraftRequest::PERMISSION,
    GitBranchSubmitRequest::PERMISSION,
    GitCommitDraftRequest::PERMISSION,
    GitCommitSubmitRequest::PERMISSION,
    GitRepositoryRequest::PERMISSION,
    GitConfigEditRequest::PERMISSION,
    GitUpdateCheckRequest::PERMISSION,
    GitDirectoryOpenRequest::PERMISSION,
    GitDirectorySelectRequest::PERMISSION,
    GitDirectoryNextRequest::PERMISSION,
    GitDirectoryPreviousRequest::PERMISSION,
    GitDirectoryAscendRequest::PERMISSION,
    GitDirectoryDescendRequest::PERMISSION,
    GitDirectoryActivateRequest::PERMISSION,
    GitDirectoryParentRequest::PERMISSION,
    GitDirectoryToggleHiddenRequest::PERMISSION,
    GitStageRequest::PERMISSION,
    GitUnstageRequest::PERMISSION,
    GitDiscardRequest::PERMISSION,
    GitFetchRequest::PERMISSION,
    GitPullRequest::PERMISSION,
    GitStageAllRequest::PERMISSION,
    GitCommitRequest::PERMISSION,
    GitPushRequest::PERMISSION,
    GitHunkRequest::PERMISSION,
    GitAmendRequest::PERMISSION,
    GitCheckoutCommitRequest::PERMISSION,
    GitCherryPickRequest::PERMISSION,
    GitCreateBranchRequest::PERMISSION,
    GitDeleteBranchRequest::PERMISSION,
    GitFastForwardRequest::PERMISSION,
    GitMergeRequest::PERMISSION,
    GitRebaseRequest::PERMISSION,
    GitRevertRequest::PERMISSION,
    GitStashDropRequest::PERMISSION,
    GitStashPopRequest::PERMISSION,
    GitStashPushRequest::PERMISSION,
];

pub(crate) struct TuiPageHostRunner;

impl TuiPageHostRunner {
    pub(crate) fn run_git(invocation: &CliInvocation) -> CliResult {
        match Self::resolve_git_url(invocation) {
            Ok(url) => Self::run_url(&url, !CliInvocationOps(invocation).flag("no-mouse"), None),
            Err(error) => CliResult(Err(error)),
        }
    }

    pub(crate) fn run_start_with_init(init: StartInitRequest, mouse_enabled: bool) -> CliResult {
        Self::run_url(START_PAGE_URL, mouse_enabled, Some(init))
    }

    pub(crate) fn run_open_url(url: &str, mouse_enabled: bool) -> CliResult {
        Self::run_url(url, mouse_enabled, None)
    }

    pub(crate) fn resolve_workspace_path(invocation: &CliInvocation) -> Result<String, String> {
        Self::resolve_workspace(invocation)
    }

    pub(crate) fn run_open(invocation: &CliInvocation) -> CliResult {
        CliInvocationOps(invocation).value("url").map_or_else(
            || CliResult(Err("vmux tui open requires a URL".into())),
            |url| Self::run_url(url, !CliInvocationOps(invocation).flag("no-mouse"), None),
        )
    }

    fn resolve_workspace(invocation: &CliInvocation) -> Result<String, String> {
        let raw_path = match CliInvocationOps(invocation).value_os("path") {
            Some(path) => {
                let candidate = PathBuf::from(path);
                if candidate.is_absolute() {
                    candidate
                } else {
                    env::current_dir()
                        .map_err(|error| error.to_string())?
                        .join(candidate)
                }
            }
            None => env::current_dir().map_err(|error| error.to_string())?,
        };
        let path = raw_path.canonicalize().unwrap_or(raw_path);
        Ok(path.to_string_lossy().into_owned())
    }

    fn resolve_git_url(invocation: &CliInvocation) -> Result<String, String> {
        let path = PathBuf::from(Self::resolve_workspace(invocation)?);
        let commit = CliInvocationOps(invocation).value("commit");
        let panel = match CliInvocationOps(invocation).value("view") {
            Some(route) => {
                GitPanel::from_route(route).ok_or_else(|| format!("unknown git view `{route}`"))?
            }
            None if commit.is_some() => GitPanel::Commits,
            None => GitPanel::Files,
        };
        GitUrl::from_view(&path, panel, commit)
            .ok_or_else(|| format!("cannot build git page URL for {}", path.display()))
    }

    fn run_url(url: &str, mouse_enabled: bool, start_init: Option<StartInitRequest>) -> CliResult {
        let options = TerminalOptions {
            mouse_enabled,
            ..TerminalOptions::default()
        };
        let mut app = App::new();
        app.add_plugins(TuiPlugin::interactive(options));
        if let Err(error) = Self.configure_page(&mut app, url, start_init, true) {
            return CliResult(Err(error));
        }
        match TuiRunner::new(options).run(app) {
            Ok(AppExit::Success) => CliResult(Ok(0)),
            Ok(AppExit::Error(code)) => CliResult(Ok(code.get())),
            Err(error) => CliResult(Err(error.to_string())),
        }
    }

    pub(crate) fn configure_page(
        &self,
        app: &mut App,
        url: &str,
        start_init: Option<StartInitRequest>,
        with_service: bool,
    ) -> Result<bevy_ecs::prelude::Entity, String> {
        app.add_plugins((GitTuiPlugin, StartTuiPlugin, WorkspacePagesTuiPlugin));

        let registrations: Vec<TuiPageRegistration> = {
            let world = app.world_mut();
            let mut query = world.query::<&TuiPageRegistration>();
            query.iter(world).copied().collect()
        };
        let Some(registration) = registrations
            .iter()
            .find(|entry| vmux_tui_dom::TuiPageMatcher(entry).answers_for(url))
        else {
            let supported: Vec<&str> = registrations.iter().map(|entry| entry.url).collect();
            return Err(format!(
                "unsupported TUI page URL `{url}` (supported: {})",
                supported.join(", ")
            ));
        };

        let is_start = url.starts_with(START_PAGE_URL) || url.starts_with(SESSIONS_PAGE_URL);
        if is_start && with_service {
            app.add_plugins(ServiceBridgePlugin::default());
        }

        let (title, permissions) = if is_start {
            ("Start", START_PERMISSIONS)
        } else if let Some(workspace_title) = self.workspace_page_title(url) {
            (workspace_title, WORKSPACE_PAGE_PERMISSIONS)
        } else {
            ("Git", GIT_PERMISSIONS)
        };
        let mut surface = UiSurface::new(registration.url, title, permissions).owning_subtree();
        surface.metadata.url = url.to_string();
        let page = app
            .world_mut()
            .spawn((surface, PagePresented, TuiPage::new(registration.component)))
            .id();

        let cwd = env::current_dir()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_else(|_| ".".to_string());
        if is_start {
            let init = start_init.unwrap_or_else(|| StartInitRequest {
                workspace: cwd,
                ..StartInitRequest::default()
            });
            app.world_mut()
                .write_message(UiReceiveRaw::from_event(page, url, (1, 1, 1), &init));
        } else if self.dispatch_workspace_init(app, page, url, cwd) {
        } else if let Some(repo_path) = GitUrl::parse(url) {
            let mut request = GitRepositoryRequest::at(repo_path.to_string_lossy().into_owned());
            if let Some(commit) = GitUrl::commit(url) {
                request = request.with_commit(Some(commit));
            }
            app.world_mut()
                .write_message(UiReceiveRaw::from_event(page, url, (1, 1, 1), &request));
        }

        Ok(page)
    }

    fn workspace_page_title(&self, url: &str) -> Option<&'static str> {
        if url.starts_with(EDITOR_PAGE_URL) || url.starts_with(FILE_PAGE_PREFIX) {
            Some("Editor")
        } else if url.starts_with(KNOWLEDGE_PAGE_URL) {
            Some("Knowledge")
        } else if url.starts_with(TASKS_PAGE_URL) {
            Some("Tasks")
        } else if url.starts_with(WORKFLOWS_PAGE_URL) {
            Some("Workflows")
        } else if url.starts_with(CONTAINERS_PAGE_URL) {
            Some("Containers")
        } else {
            None
        }
    }

    fn dispatch_workspace_init(
        &self,
        app: &mut App,
        page: bevy_ecs::prelude::Entity,
        url: &str,
        cwd: String,
    ) -> bool {
        if url.starts_with(EDITOR_PAGE_URL) || url.starts_with(FILE_PAGE_PREFIX) {
            let (workspace, file) = if let Some(raw) = url.strip_prefix(FILE_PAGE_PREFIX) {
                let path = PathBuf::from(raw);
                if path.is_dir() {
                    (path.to_string_lossy().into_owned(), None)
                } else {
                    let cwd_path = PathBuf::from(&cwd);
                    let within_cwd = path.strip_prefix(&cwd_path).ok().or_else(|| {
                        let cf = path.canonicalize().ok()?;
                        let cc = cwd_path.canonicalize().ok()?;
                        cf.strip_prefix(&cc)
                            .ok()
                            .map(PathBuf::from)
                            .and_then(|_| None)
                    });
                    if let Some(rel) = within_cwd {
                        (cwd, Some(rel.to_string_lossy().into_owned()))
                    } else if let (Ok(cf), Ok(cc)) = (path.canonicalize(), cwd_path.canonicalize())
                        && let Ok(rel) = cf.strip_prefix(&cc)
                    {
                        (cwd, Some(rel.to_string_lossy().into_owned()))
                    } else {
                        let parent = path
                            .parent()
                            .map(|p| p.to_string_lossy().into_owned())
                            .unwrap_or(cwd);
                        let rel = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| raw.to_string());
                        (parent, Some(rel))
                    }
                }
            } else {
                (cwd, None)
            };
            app.world_mut().write_message(UiReceiveRaw::from_event(
                page,
                url,
                (1, 1, 1),
                &EditorTuiInitRequest { workspace, file },
            ));
            return true;
        }
        if url.starts_with(KNOWLEDGE_PAGE_URL) {
            app.world_mut().write_message(UiReceiveRaw::from_event(
                page,
                url,
                (1, 1, 1),
                &KnowledgeTuiInitRequest { root: None },
            ));
            return true;
        }
        if url.starts_with(TASKS_PAGE_URL) {
            app.world_mut().write_message(UiReceiveRaw::from_event(
                page,
                url,
                (1, 1, 1),
                &TasksTuiInitRequest { workspace: cwd },
            ));
            return true;
        }
        if url.starts_with(WORKFLOWS_PAGE_URL) {
            app.world_mut().write_message(UiReceiveRaw::from_event(
                page,
                url,
                (1, 1, 1),
                &WorkflowsTuiInitRequest { workspace: cwd },
            ));
            return true;
        }
        if url.starts_with(CONTAINERS_PAGE_URL) {
            app.world_mut().write_message(UiReceiveRaw::from_event(
                page,
                url,
                (1, 1, 1),
                &ContainersTuiInitRequest,
            ));
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use bevy_app::{App, AppExit, Last};
    use bevy_ecs::prelude::{MessageReader, ResMut, Resource};
    use vmux_api::protocol::ClientMessage;
    use vmux_ecs::service::{ServiceConnected, ServiceRequest};
    use vmux_tui_dom::{TuiKeyCode, TuiKeyEvent, TuiKeyModifiers, TuiPlugin, TuiTerminalInput};

    use super::*;

    #[derive(Resource, Default)]
    struct CapturedRequests(Vec<ClientMessage>);

    fn capture_requests(
        mut reader: MessageReader<ServiceRequest>,
        mut captured: ResMut<CapturedRequests>,
    ) {
        for request in reader.read() {
            captured.0.push(request.0.clone());
        }
    }

    #[test]
    fn sessions_route_registers_permissions_under_sessions_url() {
        let mut app = App::new();
        app.init_resource::<CapturedRequests>()
            .add_plugins(TuiPlugin::headless(100, 30))
            .add_systems(Last, capture_requests);
        app.world_mut().spawn(ServiceConnected);

        let workspace = tempfile::tempdir().unwrap();
        let init = StartInitRequest {
            workspace: workspace.path().to_string_lossy().into_owned(),
            agent: Some("claude".to_string()),
            ..StartInitRequest::default()
        };
        TuiPageHostRunner
            .configure_page(&mut app, SESSIONS_PAGE_URL, Some(init), false)
            .expect("sessions route should configure");

        for _ in 0..4 {
            app.update();
        }
        let requests = std::mem::take(&mut app.world_mut().resource_mut::<CapturedRequests>().0);
        assert!(
            requests.iter().any(|msg| matches!(
                msg,
                ClientMessage::ListAcpSessions { agent_id, .. } if agent_id == "claude"
            )),
            "expected StartInitRequest on vmux://sessions/ to pass permissions, got: {requests:?}"
        );

        app.world_mut()
            .write_message(TuiTerminalInput::Key(TuiKeyEvent::with_modifiers(
                TuiKeyCode::Char('c'),
                TuiKeyModifiers {
                    ctrl: true,
                    ..TuiKeyModifiers::default()
                },
            )));
        let mut exited = None;
        for _ in 0..4 {
            app.update();
            if let Some(exit) = app.should_exit() {
                exited = Some(exit);
                break;
            }
        }
        assert_eq!(
            exited,
            Some(AppExit::Success),
            "expected StartExitRequest on vmux://sessions/ to pass permissions"
        );
    }

    #[test]
    fn scriptable_start_formats_plain_stdout_without_tty_or_json() {
        let init = StartInitRequest {
            workspace: "/work/pulse-api".to_string(),
            agent: Some("claude".to_string()),
            model: Some("sonnet".to_string()),
            mode: None,
            resume: None,
            resume_latest: true,
            initial_prompt: Some("Fix failing tests".to_string()),
        };
        let output = crate::cli::StartCliSummary(&init).format();
        assert!(output.contains("workspace: /work/pulse-api"));
        assert!(output.contains("agent: claude"));
        assert!(output.contains("resume: latest"));
        assert!(output.contains("prompt: Fix failing tests"));
        assert!(output.contains("vmux tui start"));
        assert!(!output.trim_start().starts_with('{'));
    }
}

use std::env;
use std::path::PathBuf;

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
use vmux_git::{GIT_PAGE_URL, GitTuiPlugin, GitUrl};
use vmux_tui_dom::{TerminalOptions, TuiPage, TuiPageRegistration, TuiPlugin, TuiRunner};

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
        let url = match Self::resolve_git_url(invocation) {
            Ok(url) => url,
            Err(error) => return CliResult(Err(error)),
        };
        Self::run_url(&url, !invocation.flag("no-mouse"))
    }

    pub(crate) fn run_open(invocation: &CliInvocation) -> CliResult {
        let Some(url) = invocation.value("url") else {
            return CliResult(Err("vmux tui open requires a URL".into()));
        };
        Self::run_url(url, !invocation.flag("no-mouse"))
    }

    fn resolve_git_url(invocation: &CliInvocation) -> Result<String, String> {
        let raw_path = match invocation.value_os("path") {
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
        let commit = invocation.value("commit");
        let panel = match invocation.value("view") {
            Some(route) => {
                GitPanel::from_route(route).ok_or_else(|| format!("unknown git view `{route}`"))?
            }
            None if commit.is_some() => GitPanel::Commits,
            None => GitPanel::Files,
        };
        GitUrl::from_view(&path, panel, commit)
            .ok_or_else(|| format!("cannot build git page URL for {}", path.display()))
    }

    fn run_url(url: &str, mouse_enabled: bool) -> CliResult {
        let options = TerminalOptions {
            mouse_enabled,
            ..TerminalOptions::default()
        };
        let mut app = App::new();
        app.add_plugins((TuiPlugin::interactive(options), GitTuiPlugin));

        let registrations: Vec<TuiPageRegistration> = {
            let world = app.world_mut();
            let mut query = world.query::<&TuiPageRegistration>();
            query.iter(world).copied().collect()
        };
        let Some(registration) = registrations.iter().find(|entry| entry.answers_for(url)) else {
            let supported: Vec<&str> = registrations.iter().map(|entry| entry.url).collect();
            return CliResult(Err(format!(
                "unsupported TUI page URL `{url}` (supported: {})",
                supported.join(", ")
            )));
        };

        let mut surface = UiSurface::new(GIT_PAGE_URL, "Git", GIT_PERMISSIONS).owning_subtree();
        surface.metadata.url = url.to_string();
        let page = app
            .world_mut()
            .spawn((surface, PagePresented, TuiPage::new(registration.component)))
            .id();

        if let Some(repo_path) = GitUrl::parse(url) {
            let mut request = GitRepositoryRequest::at(repo_path.to_string_lossy().into_owned());
            if let Some(commit) = GitUrl::commit(url) {
                request = request.with_commit(Some(commit));
            }
            app.world_mut()
                .write_message(UiReceiveRaw::from_event(page, url, (1, 1, 1), &request));
        }

        match TuiRunner::new(options).run(app) {
            Ok(AppExit::Success) => CliResult(Ok(0)),
            Ok(AppExit::Error(code)) => CliResult(Ok(code.get())),
            Err(error) => CliResult(Err(error.to_string())),
        }
    }
}

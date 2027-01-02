#![allow(non_snake_case)]

use std::marker::PhantomData;

use bevy_app::{App, Plugin};
use dioxus::prelude::*;
use vmux_contract::git_ui::{
    AmendRequest, BranchCollectionSelectRequest, BranchDiffSelectRequest, BranchDraftRequest,
    BranchFileSelectRequest, BranchFilesNextRequest, BranchFilesRetryRequest,
    BranchPromptCloseRequest, BranchSelectRequest, BranchSubmitRequest, CatalogNextRequest,
    CatalogRetryRequest, CheckoutCommitRequest, CherryPickRequest, CommitDraftRequest,
    CommitSelectRequest, CommitSubmitRequest, CreateBranchRequest, DiffNextRequest,
    DiffRetryRequest, DiffRevealRequest, DiffSeekRequest, DiscardFileRequest, FileSelectRequest,
    HunkRequest, PanelSelectRequest, PushRequest, RepositoryPickerRequest, RepositoryRequest,
    RevertRequest, ShortcutHelpRequest, StageAllRequest, StageRequest, StashDropRequest,
    StashPopRequest, StashPushRequest, StashSelectRequest, UnstageRequest,
};
use vmux_contract::git_url::{GIT_PAGE_URL, GitFeature, LEGACY_GIT_PAGE_URL, PROJECTS_PAGE_URL};
use vmux_ecs::page::{HostedPage, PageManifestPlugin, PrewarmPage};
use vmux_git::ui::{Callbacks, DiffCallbacks};
use vmux_git::{CommandInvocation, GIT_COMMAND_IDS, GitReviewPlugin, RouteCodec, UiRoutes};
use vmux_manifest::command::MappedCommandPlugin;
use vmux_manifest::manifest::ManifestPlugin;
use vmux_ui::hooks::send;

use bridge::GitPageBridgePlugin;
use contract::{
    ReviewDraftAddRequest, ReviewDraftClearRequest, ReviewDraftRemoveRequest, ReviewSubmitRequest,
    ReviewSyncRequest, ReviewToggleRequest,
};

mod bridge;
mod contract;

#[vmux_page::page(
    owner = GitFeature,
    component = GitPageView,
    document_url = "git://git/",
    states = [
        vmux_api::address::PageAddressUiState,
        vmux_ui::theme::ThemeUiState,
        vmux_git::state::RepositoryUiState,
        vmux_git::review::ReviewUiState,
        vmux_api::annotation::AnnotationUiState,
        vmux_api::input::KeyClaimsUiState,
        vmux_api::page_location::PageLocationUiState
    ],
    subtree
)]
pub(crate) struct GitPage;

#[component]
fn GitPageView() -> Element {
    let callbacks = use_hook(|| {
        let diff = DiffCallbacks {
            on_retry: EventHandler::new(move |()| {
                let _ = send(&DiffRetryRequest);
            }),
            on_next: EventHandler::new(move |(generation, revision)| {
                let _ = send(&DiffNextRequest {
                    generation,
                    revision,
                });
            }),
            on_seek: EventHandler::new(move |(generation, revision, path)| {
                let _ = send(&DiffSeekRequest {
                    generation,
                    revision,
                    path,
                });
            }),
            on_reveal: EventHandler::new(move |(generation, revision, start, end)| {
                let _ = send(&DiffRevealRequest {
                    generation,
                    revision,
                    start,
                    end,
                });
            }),
            on_hunk: EventHandler::new(move |(repo_root, path, path_bytes, hunk, accept)| {
                let _ = send(&HunkRequest {
                    repo_root,
                    path,
                    path_bytes,
                    hunk,
                    accept,
                });
            }),
        };
        Callbacks {
            diff,
            on_panel_select: EventHandler::new(move |panel| {
                let _ = send(&PanelSelectRequest { panel });
            }),
            on_shortcut_help: EventHandler::new(move |visible| {
                let _ = send(&ShortcutHelpRequest { visible });
            }),
            on_file_select: EventHandler::new(move |path_bytes| {
                let _ = send(&FileSelectRequest { path_bytes });
            }),
            on_branch_file_select: EventHandler::new(move |path_bytes| {
                let _ = send(&BranchFileSelectRequest { path_bytes });
            }),
            on_branch_files_next: EventHandler::new(move |()| {
                let _ = send(&BranchFilesNextRequest);
            }),
            on_branch_files_retry: EventHandler::new(move |()| {
                let _ = send(&BranchFilesRetryRequest);
            }),
            on_catalog_next: EventHandler::new(move |catalog| {
                let _ = send(&CatalogNextRequest { catalog });
            }),
            on_catalog_retry: EventHandler::new(move |catalog| {
                let _ = send(&CatalogRetryRequest { catalog });
            }),
            on_branch_collection_select: EventHandler::new(move |collection| {
                let _ = send(&BranchCollectionSelectRequest { collection });
            }),
            on_branch_select: EventHandler::new(move |reference| {
                let _ = send(&BranchSelectRequest { reference });
            }),
            on_commit_select: EventHandler::new(move |commit| {
                let _ = send(&CommitSelectRequest { commit });
            }),
            on_branch_diff_select: EventHandler::new(move |()| {
                let _ = send(&BranchDiffSelectRequest);
            }),
            on_stash_select: EventHandler::new(move |reference| {
                let _ = send(&StashSelectRequest { reference });
            }),
            on_discard_file: EventHandler::new(move |path_bytes| {
                let _ = send(&DiscardFileRequest { path_bytes });
            }),
            on_branch_prompt_close: EventHandler::new(move |()| {
                let _ = send(&BranchPromptCloseRequest);
            }),
            on_branch_draft: EventHandler::new(move |draft| {
                let _ = send(&BranchDraftRequest { draft });
            }),
            on_branch_submit: EventHandler::new(move |()| {
                let _ = send(&BranchSubmitRequest);
            }),
            on_commit_draft: EventHandler::new(move |message| {
                let _ = send(&CommitDraftRequest { message });
            }),
            on_commit_submit: EventHandler::new(move |()| {
                let _ = send(&CommitSubmitRequest);
            }),
            on_open_repository: EventHandler::new(
                move |(path, label, branch, commit, request_id)| {
                    let _ = send(&RepositoryRequest {
                        path,
                        label,
                        branch,
                        commit,
                        request_id,
                    });
                },
            ),
            on_repository_picker: EventHandler::new(move |path| {
                let _ = send(&RepositoryPickerRequest { path });
            }),
            on_stage: EventHandler::new(move |(repo_root, path, path_bytes)| {
                let _ = send(&StageRequest {
                    repo_root,
                    path,
                    path_bytes,
                });
            }),
            on_unstage: EventHandler::new(move |(repo_root, path, path_bytes)| {
                let _ = send(&UnstageRequest {
                    repo_root,
                    path,
                    path_bytes,
                });
            }),
            on_push: EventHandler::new(move |path| {
                let _ = send(&PushRequest { path });
            }),
            on_stage_all: EventHandler::new(move |path| {
                let _ = send(&StageAllRequest { path });
            }),
            on_amend: EventHandler::new(move |repo_root| {
                let _ = send(&AmendRequest { repo_root });
            }),
            on_checkout_commit: EventHandler::new(move |(repo_root, commit)| {
                let _ = send(&CheckoutCommitRequest { repo_root, commit });
            }),
            on_cherry_pick: EventHandler::new(move |(repo_root, commit)| {
                let _ = send(&CherryPickRequest { repo_root, commit });
            }),
            on_create_branch: EventHandler::new(move |(repo_root, branch, start_point)| {
                let _ = send(&CreateBranchRequest {
                    repo_root,
                    branch,
                    start_point,
                });
            }),
            on_revert: EventHandler::new(move |(repo_root, commit)| {
                let _ = send(&RevertRequest { repo_root, commit });
            }),
            on_stash_drop: EventHandler::new(move |(repo_root, reference)| {
                let _ = send(&StashDropRequest {
                    repo_root,
                    reference,
                });
            }),
            on_stash_pop: EventHandler::new(move |(repo_root, reference)| {
                let _ = send(&StashPopRequest {
                    repo_root,
                    reference,
                });
            }),
            on_stash_push: EventHandler::new(move |repo_root| {
                let _ = send(&StashPushRequest { repo_root });
            }),
            on_review_toggle: EventHandler::new(move |()| {
                let _ = send(&ReviewToggleRequest);
            }),
            on_review_sync: EventHandler::new(move |(repo_root, pr_number)| {
                let _ = send(&ReviewSyncRequest {
                    repo_root,
                    pr_number,
                });
            }),
            on_review_draft_add: EventHandler::new(move |(path, line, side, body)| {
                let _ = send(&ReviewDraftAddRequest {
                    path,
                    line,
                    side,
                    body,
                });
            }),
            on_review_draft_remove: EventHandler::new(move |id| {
                let _ = send(&ReviewDraftRemoveRequest { id });
            }),
            on_review_draft_clear: EventHandler::new(move |()| {
                let _ = send(&ReviewDraftClearRequest);
            }),
            on_review_submit: EventHandler::new(
                move |(repo_root, pr_number, event, summary, extra_comments)| {
                    let _ = send(&ReviewSubmitRequest {
                        repo_root,
                        pr_number,
                        event,
                        summary,
                        extra_comments,
                    });
                },
            ),
        }
    });
    rsx! {
        vmux_git::ui::Page {
            routes: UiRoutes {
                root_url: GIT_PAGE_URL,
                scheme: "git",
            },
            callbacks,
        }
    }
}

pub struct GitPlugin;

impl Plugin for GitPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ManifestPlugin::new(GitFeature::MANIFEST),
            GitReviewPlugin {
                routes: RouteCodec {
                    scheme: "git",
                    legacy_prefix: Some(LEGACY_GIT_PAGE_URL),
                    attached_prefixes: &[PROJECTS_PAGE_URL],
                },
            },
            GitPageBridgePlugin,
            GitPage::plugin(),
            MappedCommandPlugin::<CommandInvocation, GitFeature> {
                ids: GIT_COMMAND_IDS,
                map: |invocation| {
                    Some(CommandInvocation {
                        page: invocation.caller,
                        id: invocation.id.clone(),
                    })
                },
                owner: PhantomData,
            },
            PageManifestPlugin::new(GitPage::manifest())
                .hosted(HostedPage::subtree(GIT_PAGE_URL, "Git"))
                .alias(HostedPage::subtree(LEGACY_GIT_PAGE_URL, "Git"))
                .prewarm(PrewarmPage::host("git", GIT_PAGE_URL, "Git", 1)),
        ));
    }
}

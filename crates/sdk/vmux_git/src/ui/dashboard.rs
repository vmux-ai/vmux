#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_api::editor::TreeWidth;
use vmux_ui::components::manager::WorkspaceLayout;
use vmux_ui::i18n::translate;
use vmux_ui::scroll::{SectionNavigated, SectionNavigation, SectionSynced};

use super::branches::BranchesCard;
use super::callbacks::Callbacks;
use super::changes::ChangesCard;
use super::diff::{BranchDiffCard, CommitDiffCard, DiffCard, StashDiffCard};
use super::empty::{RepositoryEmpty, RepositoryEmptyView};
use super::history::{HistoryCard, StashCard};
use super::review::{GitReviewDrawer, GitReviewToggleButton};
use super::shortcuts::GitShortcutHelp;
use super::state::PageState;
use super::status::{RepositoryHeader, RepositoryStatusBar};
use crate::event::{BranchFileEntry, RepositorySnapshot};
use crate::state::{CatalogProgress, OperationEligibility, Panel};

pub(super) const GIT_SIDEBAR_DEFAULT_WIDTH: u32 = TreeWidth::DEFAULT;
pub(super) const GIT_SIDEBAR_MIN_WIDTH: f64 = TreeWidth::MIN as f64;
pub(super) const GIT_SIDEBAR_MAX_VW: u32 = 32;
pub(super) const GIT_SIDEBAR_NARROW_PX: f64 = 768.0 + TreeWidth::DEFAULT as f64;
pub(super) const GIT_SIDEBAR_SQUEEZE_TOLERANCE_PX: f64 = 160.0;

#[component]
pub(super) fn GitDashboard() -> Element {
    let state = use_context::<PageState>();
    let snapshot = state.snapshot;
    let repository_loaded = use_memo(move || snapshot.read().repository.is_some());
    let navigation = SectionNavigation::from(state.active_branch_file);
    let file_query = use_signal(String::new);
    let viewed_count = use_signal(|| 0usize);
    let empty = use_memo(move || {
        RepositoryEmpty::try_from((&*snapshot.read(), &*state.controller.read())).ok()
    });

    if !repository_loaded() {
        return rsx! {};
    }

    rsx! {
        main { class: "flex min-h-0 flex-1 flex-col bg-transparent",
            if let Some(empty) = empty() {
                GitHeader { viewed_count }
                RepositoryEmptyView { state: empty }
            } else {
                WorkspaceLayout {
                    resizable: true,
                    narrow_threshold_px: GIT_SIDEBAR_NARROW_PX,
                    default_sidebar_width: GIT_SIDEBAR_DEFAULT_WIDTH,
                    min_sidebar_width: GIT_SIDEBAR_MIN_WIDTH,
                    max_sidebar_vw: GIT_SIDEBAR_MAX_VW,
                    squeeze_tolerance_px: GIT_SIDEBAR_SQUEEZE_TOLERANCE_PX,
                    initial_sidebar_open: Some(false),
                    sidebar_label: Some(translate("editor-toggle-explorer")),
                    sidebar: rsx! { GitListPane { navigation, file_query } },
                    toolbar: rsx! {
                        div { class: "flex min-w-0 items-center justify-between gap-2",
                            div { class: "min-w-0 flex-1",
                                GitHeader { viewed_count }
                            }
                            div { class: "shrink-0",
                                GitReviewToggleButton {}
                            }
                        }
                    },
                    div { class: "flex min-h-0 flex-1 flex-row overflow-hidden",
                        div { class: "flex min-h-0 min-w-0 flex-1 flex-col",
                            GitDiffPane {
                                navigation,
                                viewed_count,
                            }
                        }
                        GitReviewDrawer {
                            repo_root: snapshot
                                .read()
                                .repository
                                .as_ref()
                                .map(|repo| repo.repo_root.clone())
                                .unwrap_or_default(),
                            default_path: String::from_utf8_lossy(
                                &state.controller.read().selected_path_bytes,
                            )
                            .into_owned(),
                        }
                    }
                }
            }
            GitStatusBar {}
        }
        GitShortcutOverlay {}
    }
}

#[component]
fn GitStatusBar() -> Element {
    let state = use_context::<PageState>();
    let snapshot = state.snapshot;
    let controller = state.controller;
    let status = use_memo(move || {
        let snapshot = snapshot.read();
        let controller = controller.read();
        snapshot.repository.as_ref().map(|repo| {
            (
                repo.branch.clone(),
                repo.files.len(),
                repo.ahead,
                repo.behind,
                controller.focused_panel,
            )
        })
    });
    let Some((branch, changed_files, ahead, behind, focused_panel)) = status() else {
        return rsx! {};
    };
    rsx! {
        RepositoryStatusBar {
            branch,
            changed_files,
            ahead,
            behind,
            focused_panel,
        }
    }
}

#[derive(Clone, PartialEq)]
struct HeaderState {
    repository: Option<RepositorySnapshot>,
    focused_panel: Panel,
    selected_branch: String,
    selected_commit: String,
    can_push: bool,
    branch_checkout: Option<crate::state::BranchCheckout>,
    commits_progress: CatalogProgress,
    viewed_total: u32,
}

#[component]
fn GitHeader(viewed_count: ReadSignal<usize>) -> Element {
    let state = use_context::<PageState>();
    let snapshot = state.snapshot;
    let controller = state.controller;
    let header = use_memo(move || {
        let snapshot = snapshot.read();
        let controller = controller.read();
        HeaderState {
            repository: snapshot.repository.clone(),
            focused_panel: controller.focused_panel,
            selected_branch: controller.selected_branch.clone(),
            selected_commit: controller.selected_commit.clone(),
            can_push: controller.operations.push,
            branch_checkout: controller.operations.branch_checkout.clone(),
            commits_progress: snapshot.commits,
            viewed_total: snapshot.branch_files_total,
        }
    });
    let header = header();
    let Some(repository) = header.repository else {
        return rsx! {};
    };
    rsx! {
        RepositoryHeader {
            repository,
            focused_panel: header.focused_panel,
            selected_branch: header.selected_branch,
            selected_commit: header.selected_commit,
            can_push: header.can_push,
            branch_checkout: header.branch_checkout,
            commits_progress: header.commits_progress,
            viewed_count: viewed_count(),
            viewed_total: header.viewed_total,
        }
    }
}

#[derive(Clone, PartialEq)]
struct ListState {
    repository: Option<RepositorySnapshot>,
    panel: Panel,
    selected_path_bytes: Vec<u8>,
    selected_branch: String,
    selected_branch_path_bytes: Vec<u8>,
    selected_commit: String,
    selected_stash: String,
    confirm_discard: Vec<u8>,
    commit_message: String,
    commit_pending: String,
    operations: OperationEligibility,
    branch_files: Vec<BranchFileEntry>,
    branch_diff_paths: Vec<String>,
    branch_files_reference: String,
    branch_files_total: u32,
    branch_files_loading: bool,
    branch_files_has_more: bool,
    branch_files_error: String,
    commits: CatalogProgress,
    stashes: CatalogProgress,
}

#[component]
fn GitListPane(navigation: SectionNavigation, file_query: Signal<String>) -> Element {
    let state = use_context::<PageState>();
    let snapshot = state.snapshot;
    let controller = state.controller;
    let list = use_memo(move || {
        let snapshot = snapshot.read();
        let controller = controller.read();
        ListState {
            repository: snapshot.repository.clone(),
            panel: controller.focused_panel,
            selected_path_bytes: controller.selected_path_bytes.clone(),
            selected_branch: controller.selected_branch.clone(),
            selected_branch_path_bytes: controller.selected_branch_path_bytes.clone(),
            selected_commit: controller.selected_commit.clone(),
            selected_stash: controller.selected_stash.clone(),
            confirm_discard: controller.confirm_discard.clone(),
            commit_message: controller.commit_message.clone(),
            commit_pending: controller.commit_pending.clone(),
            operations: controller.operations.clone(),
            branch_files: snapshot.branch_files.clone(),
            branch_diff_paths: snapshot.branch_diff_paths.clone(),
            branch_files_reference: snapshot.branch_files_reference.clone(),
            branch_files_total: snapshot.branch_files_total,
            branch_files_loading: snapshot.branch_files_loading,
            branch_files_has_more: snapshot.branch_files_has_more,
            branch_files_error: snapshot.branch_files_error.clone(),
            commits: snapshot.commits,
            stashes: snapshot.stashes,
        }
    });
    let list = list();
    let Some(repository) = list.repository else {
        return rsx! {};
    };
    rsx! {
        aside { class: "relative z-20 flex min-h-0 flex-1 flex-col overflow-hidden bg-transparent",
            div { class: "flex min-h-0 flex-1 flex-col overflow-hidden",
                if list.panel == Panel::Files {
                    ChangesCard {
                        repository,
                        selected_path_bytes: list.selected_path_bytes,
                        confirm_discard: list.confirm_discard,
                        commit_message: list.commit_message,
                        commit_pending: list.commit_pending,
                        operations: list.operations,
                    }
                } else if list.panel == Panel::Branches {
                    BranchesCard {
                        files: list.branch_files,
                        files_ready: list.branch_files_reference == list.selected_branch,
                        files_total: list.branch_files_total,
                        files_loading: list.branch_files_loading,
                        files_has_more: list.branch_files_has_more,
                        files_error: list.branch_files_error,
                        selected_path_bytes: list.selected_branch_path_bytes,
                        active_path: navigation.active,
                        file_query,
                        onfileselect: move |path: String| {
                            let fragment = state.snapshot.peek().branch_files.iter()
                                .find(|entry| entry.path == path)
                                .map(|entry| crate::DiffAnchor::from(entry.path_bytes.as_slice()).0)
                                .unwrap_or_else(|| crate::DiffAnchor::from(path.as_bytes()).0);
                            let _ = SectionNavigated::from((navigation, path, fragment, true));
                        },
                    }
                } else if list.panel == Panel::Commits {
                    HistoryCard {
                        repository,
                        selected_commit: list.selected_commit,
                        operations: list.operations,
                        progress: list.commits,
                    }
                } else {
                    StashCard {
                        repository,
                        selected_stash: list.selected_stash,
                        operations: list.operations,
                        progress: list.stashes,
                    }
                }
            }
        }
    }
}

#[derive(Clone, PartialEq)]
struct DiffState {
    repository: Option<RepositorySnapshot>,
    panel: Panel,
    workspace: String,
    selected_path: String,
    selected_path_bytes: Vec<u8>,
    selected_abs_path: String,
    selected_commit: String,
    selected_branch: String,
    selected_branch_base: String,
    selected_stash: String,
    branch_files: Vec<BranchFileEntry>,
    branch_diff_paths: Vec<String>,
    branch_files_error: String,
    branch_loading: bool,
}

#[component]
fn GitDiffPane(navigation: SectionNavigation, viewed_count: Signal<usize>) -> Element {
    let callbacks = try_use_context::<Callbacks>().unwrap_or_default();
    let state = use_context::<PageState>();
    let snapshot = state.snapshot;
    let controller = state.controller;
    let selected = use_memo(move || {
        let snapshot = snapshot.read();
        let controller = controller.read();
        DiffState {
            repository: snapshot.repository.clone(),
            panel: controller.focused_panel,
            workspace: snapshot.workspace.clone(),
            selected_path: controller.selected_path.clone(),
            selected_path_bytes: controller.selected_path_bytes.clone(),
            selected_abs_path: controller.selected_abs_path.clone(),
            selected_commit: controller.selected_commit.clone(),
            selected_branch: controller.selected_branch.clone(),
            selected_branch_base: snapshot.branch_files_base_ref.clone(),
            selected_stash: controller.selected_stash.clone(),
            branch_files: snapshot.branch_files.clone(),
            branch_diff_paths: snapshot.branch_diff_paths.clone(),
            branch_files_error: snapshot.branch_files_error.clone(),
            branch_loading: snapshot.loading || snapshot.branch_files_loading,
        }
    });
    let repo_root = use_memo(move || selected.read().workspace.clone());
    let selected_path = use_memo(move || selected.read().selected_path.clone());
    let selected_path_bytes = use_memo(move || selected.read().selected_path_bytes.clone());
    let selected_abs_path = use_memo(move || selected.read().selected_abs_path.clone());
    let selected_commit = use_memo(move || selected.read().selected_commit.clone());
    let selected_stash = use_memo(move || selected.read().selected_stash.clone());
    let selected_branch = use_memo(move || selected.read().selected_branch.clone());
    let diff = state.diff;
    use_effect(move || {
        selected_branch.read();
        let mut viewed_count = viewed_count;
        let () = navigation.into();
        viewed_count.set(0);
    });
    let location = state.location;
    let mut handled_fragment = use_signal(String::new);
    use_effect(move || {
        let fragment = location.read().fragment.clone();
        if fragment.is_empty() {
            handled_fragment.set(String::new());
            let _ = SectionSynced::from((navigation, "", String::new()));
            return;
        }
        let snapshot = snapshot.read();
        let controller = controller.read();
        let key = format!(
            "{}\0{}\0{fragment}",
            snapshot.workspace, controller.selected_branch
        );
        if *handled_fragment.peek() == key {
            return;
        }
        if controller.focused_panel != Panel::Branches
            || controller.selected_branch.is_empty()
            || snapshot.branch_files_reference != controller.selected_branch
        {
            return;
        }
        let mut selected_file = None;
        for entry in &snapshot.branch_files {
            if crate::DiffAnchor::from(entry.path_bytes.as_slice()).0 == fragment {
                selected_file = Some((entry.path.clone(), entry.path_bytes.clone()));
                break;
            }
        }
        if selected_file.is_none() {
            for path in &snapshot.branch_diff_paths {
                if crate::DiffAnchor::from(path.as_bytes()).0 == fragment {
                    selected_file = Some((path.clone(), path.as_bytes().to_vec()));
                    break;
                }
            }
        }
        let Some((path, path_bytes)) = selected_file else {
            return;
        };
        handled_fragment.set(key);
        if !SectionSynced::from((navigation, fragment.as_str(), path)).0 {
            return;
        }
        callbacks.on_branch_file_select.call(path_bytes);
    });
    let selected_state = selected();
    let Some(repository) = selected_state.repository else {
        return rsx! {};
    };
    rsx! {
        section { class: "min-h-0 min-w-0 flex-1 overflow-hidden bg-transparent px-2.5 pb-2.5",
            if selected_state.panel == Panel::Branches {
                BranchDiffCard {
                    base_ref: selected_state.selected_branch_base,
                    files: selected_state.branch_files,
                    expected_paths: selected_state.branch_diff_paths,
                    repo_root,
                    selected_branch,
                    reveal_path: navigation.reveal,
                    onactivefile: move |path: String| {
                        let snapshot = state.snapshot.peek();
                        let Some(entry) = snapshot.branch_files.iter().find(|entry| entry.path == path) else {
                            return;
                        };
                        let _ = SectionNavigated::from((
                            navigation,
                            path,
                            crate::DiffAnchor::from(entry.path_bytes.as_slice()).0,
                            false,
                        ));
                    },
                    diff_viewport: diff.viewport,
                    diff_rows: diff.rows,
                    rows_from: diff.rows_from,
                    loading: (diff.loading)() || selected_state.branch_loading,
                    error: selected_state.branch_files_error,
                    onviewedchange: Some(EventHandler::new(move |count| {
                        let mut viewed_count = viewed_count;
                        viewed_count.set(count);
                    })),
                }
            } else if selected_state.panel == Panel::Commits {
                CommitDiffCard {
                    repository,
                    repo_root,
                    selected_commit,
                    diff_viewport: diff.viewport,
                    diff_rows: diff.rows,
                    rows_from: diff.rows_from,
                    loading: (diff.loading)(),
                }
            } else if selected_state.panel == Panel::Stash {
                StashDiffCard {
                    repository,
                    repo_root,
                    selected_stash,
                    diff_viewport: diff.viewport,
                    diff_rows: diff.rows,
                    rows_from: diff.rows_from,
                    loading: (diff.loading)(),
                }
            } else {
                DiffCard {
                    repo_root,
                    selected_path,
                    selected_path_bytes,
                    selected_abs_path,
                    diff_viewport: diff.viewport,
                    diff_rows: diff.rows,
                    rows_from: diff.rows_from,
                    loading: (diff.loading)(),
                }
            }
        }
    }
}

#[component]
fn GitShortcutOverlay() -> Element {
    let state = use_context::<PageState>();
    let controller = state.controller;
    let visible = use_memo(move || controller.read().shortcut_help_visible);
    rsx! {
        if visible() {
            GitShortcutHelp {}
        }
    }
}

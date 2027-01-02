use dioxus::prelude::*;
use vmux_api::space::ProjectActivateRequest;
use vmux_ui::components::dropdown::Dropdown;
use vmux_ui::components::empty_state::{EmptyState, SkeletonRows};
use vmux_ui::components::manager::{ManagerSearchRow, WorkspaceLayout};
use vmux_ui::components::notice_banner::{NoticeBanner, NoticeTone};
use vmux_ui::components::project_picker::ProjectSelectPopup;
use vmux_ui::components::skeleton::Skeleton;
use vmux_ui::components::tree_row::FileTreeSkeleton;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;
use vmux_ui::icon::{BuiltinIconView, LineIcon, LineIconView};

use super::callbacks::Callbacks;
use super::state::{NextRepositoryRequestId, PageState};
use crate::state::{PageControllerState, PageSnapshot, Panel};

#[derive(Clone, PartialEq)]
pub(super) enum RepositoryEmpty {
    WorkingTree,
    Branch { comparison: String },
    Commits,
    Stashes,
}

impl TryFrom<(&PageSnapshot, &PageControllerState)> for RepositoryEmpty {
    type Error = ();

    fn try_from(
        (snapshot, controller): (&PageSnapshot, &PageControllerState),
    ) -> Result<Self, Self::Error> {
        let repository = snapshot.repository.as_ref().ok_or(())?;
        if snapshot.loading || !snapshot.message.is_empty() || !controller.commit_pending.is_empty()
        {
            return Err(());
        }
        match controller.focused_panel {
            Panel::Files if repository.files.is_empty() => Ok(Self::WorkingTree),
            Panel::Branches
                if !snapshot.branch_files_loading
                    && snapshot.branch_files_error.is_empty()
                    && !controller.selected_branch.is_empty()
                    && snapshot.branch_files_reference == controller.selected_branch
                    && snapshot.branch_files_total == 0
                    && snapshot.branch_files.is_empty()
                    && snapshot.branch_diff_paths.is_empty()
                    && !snapshot.branch_files_has_more =>
            {
                let comparison = if snapshot.branch_files_base_ref.is_empty() {
                    controller.selected_branch.clone()
                } else {
                    format!(
                        "{}…{}",
                        snapshot.branch_files_base_ref, controller.selected_branch
                    )
                };
                Ok(Self::Branch { comparison })
            }
            Panel::Commits
                if repository.commits.is_empty()
                    && snapshot.commits.loaded
                    && !snapshot.commits.loading
                    && !snapshot.commits.failed =>
            {
                Ok(Self::Commits)
            }
            Panel::Stash
                if repository.stashes.is_empty()
                    && snapshot.stashes.loaded
                    && !snapshot.stashes.loading
                    && !snapshot.stashes.failed =>
            {
                Ok(Self::Stashes)
            }
            _ => Err(()),
        }
    }
}

#[component]
pub(super) fn RepositoryEmptyView(state: RepositoryEmpty) -> Element {
    let icon = match state {
        RepositoryEmpty::WorkingTree => LineIcon::Check,
        RepositoryEmpty::Branch { .. } => LineIcon::GitBranch,
        RepositoryEmpty::Commits => LineIcon::GitCommit,
        RepositoryEmpty::Stashes => LineIcon::Archive,
    };
    let title = translate(match state {
        RepositoryEmpty::WorkingTree => "git-repository-clean",
        RepositoryEmpty::Branch { .. } => "git-no-changes",
        RepositoryEmpty::Commits => "git-no-commits",
        RepositoryEmpty::Stashes => "git-no-stashes",
    });
    let detail = match state {
        RepositoryEmpty::Branch { comparison } => comparison,
        _ => String::new(),
    };
    rsx! {
        EmptyState {
            icon: Some(icon),
            title,
            detail,
            class: "min-h-0 flex-1".to_string(),
        }
    }
}

#[cfg(test)]
mod repository_empty_tests {
    use bevy_ecs::prelude::Entity;

    use super::*;

    #[test]
    fn empty_branch_waits_for_the_requested_comparison_to_finish() {
        let mut snapshot = PageSnapshot {
            repository: Some(crate::event::RepositorySnapshot::from(
                &crate::event::RepositoryRequest::from((Entity::PLACEHOLDER, "/repo")),
            )),
            ..Default::default()
        };
        let controller = PageControllerState {
            focused_panel: Panel::Branches,
            selected_branch: "topic".into(),
            ..Default::default()
        };
        assert!(RepositoryEmpty::try_from((&snapshot, &controller)).is_err());
        snapshot.branch_files_reference = "topic".into();
        snapshot.branch_files_loading = true;
        assert!(RepositoryEmpty::try_from((&snapshot, &controller)).is_err());
        snapshot.branch_files_loading = false;
        snapshot.loading = false;
        assert!(matches!(
            RepositoryEmpty::try_from((&snapshot, &controller)),
            Ok(RepositoryEmpty::Branch { .. })
        ));
        snapshot.branch_files_has_more = true;
        assert!(RepositoryEmpty::try_from((&snapshot, &controller)).is_err());
    }
}

#[component]
pub(super) fn EmptyRepository() -> Element {
    let callbacks = try_use_context::<Callbacks>().unwrap_or_default();
    let page = use_context::<PageState>();
    let snapshot = page.snapshot;
    let projects = page.projects;
    let ui = snapshot();
    let loading = ui.loading;
    let workspace = ui.workspace;
    let message = ui.message;
    let mut open = use_signal(|| false);
    if loading {
        return rsx! { GitLoadingSkeleton {} };
    }
    let rows = projects().rows;
    let current = rows.iter().find(|project| project.is_active).cloned();
    let current_label = current
        .as_ref()
        .map(|project| project.label.clone())
        .filter(|label| !label.is_empty())
        .unwrap_or_else(|| translate("agent-project-select"));
    let current_path = current
        .as_ref()
        .map(|project| project.path.clone())
        .filter(|path| !path.is_empty())
        .unwrap_or_else(|| workspace.clone());
    rsx! {
        main { class: "flex min-h-0 flex-1 items-center justify-center bg-background px-6 py-10 text-foreground",
            div { class: "flex w-full max-w-sm flex-col items-center text-center",
                LineIconView { icon: LineIcon::GitBranch, class: "h-7 w-7 text-muted-foreground" }
                h2 { class: "mt-4 text-base font-semibold", {translate("git-no-repository")} }
                Dropdown {
                    class: "mt-5 w-full".to_string(),
                    open: open(),
                    on_dismiss: move |_| open.set(false),
                    button {
                        r#type: "button",
                        class: "flex h-10 w-full items-center gap-2 rounded-lg bg-foreground/[0.055] px-3 text-left text-ui text-foreground outline-none transition-colors hover:bg-foreground/[0.085] focus-visible:bg-foreground/[0.085]",
                        onclick: move |_| open.set(!open()),
                        BuiltinIconView {
                            icon: vmux_api::BuiltinIcon::Project,
                            class: "size-4 shrink-0 text-muted-foreground".to_string(),
                        }
                        span { class: "min-w-0 flex-1 truncate font-medium", "{current_label}" }
                    }
                    if open() {
                        ProjectSelectPopup {
                            projects: rows,
                            selected_path: current.as_ref().map(|project| project.path.clone()).unwrap_or_default(),
                            match_width: true,
                            class: "text-left outline-none".to_string(),
                            add_label: Some(translate("agent-project-choose-another")),
                            empty_label: Some(translate("agent-project-none")),
                            on_pick: move |project: vmux_api::ProjectRow| {
                                open.set(false);
                                let request_id = NextRepositoryRequestId::from(page).0;
                                callbacks.on_open_repository.call((
                                    project.path.clone(),
                                    project.label,
                                    project.branch,
                                    String::new(),
                                    request_id,
                                ));
                                let _ = send(&ProjectActivateRequest {
                                    path: project.path,
                                    branch: String::new(),
                                    checkout: String::new(),
                                    pane_id: None,
                                });
                            },
                            on_add: move |_| {
                                open.set(false);
                                callbacks.on_repository_picker.call(workspace.clone());
                            },
                        }
                    }
                }
                if !message.is_empty() {
                    NoticeBanner {
                        tone: NoticeTone::Error,
                        title: message,
                        compact: true,
                        class: "mt-3 text-left".to_string(),
                    }
                } else if !current_path.is_empty() {
                    p { class: "mt-3 max-w-full truncate font-mono text-[10px] text-muted-foreground", "{current_path}" }
                }
            }
        }
    }
}

#[component]
fn GitLoadingSkeleton() -> Element {
    rsx! {
        main { class: "flex min-h-0 flex-1 flex-col bg-transparent text-foreground", "data-vmux-loading-surface": "",
            WorkspaceLayout {
                resizable: true,
                narrow_threshold_px: super::dashboard::GIT_SIDEBAR_NARROW_PX,
                default_sidebar_width: super::dashboard::GIT_SIDEBAR_DEFAULT_WIDTH,
                min_sidebar_width: super::dashboard::GIT_SIDEBAR_MIN_WIDTH,
                max_sidebar_vw: super::dashboard::GIT_SIDEBAR_MAX_VW,
                squeeze_tolerance_px: super::dashboard::GIT_SIDEBAR_SQUEEZE_TOLERANCE_PX,
                initial_sidebar_open: Some(false),
                sidebar: rsx! {
                    aside { class: "flex min-h-0 flex-1 flex-col overflow-hidden bg-transparent",
                        ManagerSearchRow {
                            div { class: "flex h-7 min-w-0 flex-1 items-center gap-1.5 px-1",
                                LineIconView { icon: LineIcon::Search, class: "size-3.5 shrink-0 text-muted-foreground/70" }
                                Skeleton { class: "h-2 w-20 bg-foreground/[0.045]" }
                            }
                        }
                        div { class: "min-h-0 flex-1 overflow-hidden px-2 pb-2",
                            FileTreeSkeleton { rows: 4, class: "py-2" }
                        }
                    }
                },
                toolbar: rsx! {
                    div { class: "flex items-center justify-end gap-2",
                        Skeleton { class: "h-2 w-16 bg-foreground/[0.045]" }
                        Skeleton { class: "h-7 w-16 rounded-md bg-foreground/[0.055]" }
                    }
                },
                section { class: "min-h-0 min-w-0 flex-1 overflow-hidden bg-transparent px-2.5 pb-2.5",
                    SkeletonRows {
                        count: 4,
                        row_height: 36,
                        class: "px-3 py-3".to_string(),
                    }
                }
            }
        }
    }
}

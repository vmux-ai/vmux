#![allow(non_snake_case)]

use std::collections::HashMap;

use dioxus::prelude::*;
use vmux_api::session::SessionRoute;
use vmux_api::space::{ProjectRemoveRequest, ProjectRenameRequest};
use vmux_contract::event::space::ProjectActivateRequest;
use vmux_contract::event::{ProjectPickerRequest, ProjectRow, ProjectRowKind};
use vmux_contract::git_url::ParsedGitUrl;
use vmux_ui::components::avatar::IdentityOrb;
use vmux_ui::components::dropdown::{DropdownPlacement, DropdownPopup};
use vmux_ui::components::project_picker::ProjectSelectPopup;
use vmux_ui::components::sheet::SheetSelectorRow;
use vmux_ui::hooks::{OptimisticMap, Pending, send, use_optimistic_map, use_ui_selector};
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};

use crate::event::{
    ActiveSession, ActiveWorkspaceProject, SideSheetProjectPageOpenRequest, TabBoundary,
    WorkspaceBranch,
};

use super::LayoutDropdown;
use super::stack::StackIcon;
use super::state::LayoutUi;

#[component]
pub(crate) fn ActiveSessionPanel(session: ActiveSession) -> Element {
    let ActiveSession {
        page,
        task,
        project,
        boundary,
        pane_id,
        ..
    } = session;
    let projects = use_ui_selector(use_context::<LayoutUi>().binding, |state| {
        state.projects.clone()
    })();
    let project =
        project.unwrap_or_else(|| ActiveWorkspaceProject::from((projects, boundary.as_ref())));
    let title = if let Some(task) = task.as_ref().filter(|task| !task.name.trim().is_empty()) {
        task.name.clone()
    } else if page.title.trim().is_empty() {
        page.url.clone()
    } else {
        page.title.clone()
    };
    let subtitle = task
        .as_ref()
        .map(|task| task.description.trim().to_string())
        .filter(|description| !description.is_empty());
    rsx! {
        div { class: "relative w-full max-w-full min-w-0 overflow-visible pt-0.5 pb-1 @max-[12rem]:py-0.5",
            div { class: "flex h-8 w-full min-w-0 items-center gap-2 overflow-hidden rounded-md px-2 @max-[12rem]:gap-1.5 @max-[12rem]:px-1",
                div { class: "flex size-6 shrink-0 items-center justify-center",
                    StackIcon {
                        icon: page.icon.clone(),
                        url: page.url.clone(),
                        title: title.clone(),
                    }
                }
                span {
                    class: "block min-w-0 flex-1 truncate whitespace-nowrap text-ui font-medium text-foreground",
                    title: "{title}",
                    "{title}"
                }
            }
            if let Some(description) = subtitle {
                div { class: "min-w-0 overflow-hidden pl-10 pr-2 pb-1 @max-[12rem]:pl-8 @max-[12rem]:pr-1",
                    span {
                        class: "block truncate whitespace-nowrap text-[10px] text-muted-foreground",
                        title: "{description}",
                        "{description}"
                    }
                }
            } else {
                CurrentPagePath { url: page.url.clone() }
            }
            div { class: "mt-0.5 flex min-w-0 flex-col gap-0.5",
                ActiveWorkspaceProjectTree {
                    project,
                    pane_id,
                }
            }
            if let Some(boundary) = boundary {
                if boundary.is_git_repo && (boundary.insertions > 0 || boundary.deletions > 0) {
                    div { class: "flex h-7 min-w-0 items-center gap-2 px-2 font-mono text-[10px] tabular-nums",
                        span { class: "text-success", "+{boundary.insertions}" }
                        span { class: "text-destructive", "−{boundary.deletions}" }
                    }
                }
            }
        }
    }
}

impl From<(crate::event::TabBoundaryState, Option<&TabBoundary>)> for ActiveWorkspaceProject {
    fn from((state, boundary): (crate::event::TabBoundaryState, Option<&TabBoundary>)) -> Self {
        let mut choices: Vec<ProjectRow> = Vec::new();
        for row in state.projects {
            if row.depth != 0 || row.missing || row.kind != ProjectRowKind::Project {
                continue;
            }
            if choices
                .iter()
                .any(|held| held.identity_seed() == row.identity_seed())
            {
                continue;
            }
            choices.push(row);
        }
        let root = if let Some(boundary) = boundary {
            choices
                .iter()
                .find(|row| row.path == boundary.effective_dir)
                .cloned()
                .unwrap_or_else(|| ProjectRow {
                    path: boundary.effective_dir.clone(),
                    label: if boundary.repository.is_empty() {
                        translate("agent-project-select")
                    } else {
                        boundary.repository.clone()
                    },
                    display_path: boundary.project_dir.clone(),
                    ..Default::default()
                })
        } else {
            ProjectRow {
                label: translate("agent-project-select"),
                ..Default::default()
            }
        };
        Self {
            root,
            choices,
            children: Vec::new(),
            project_dir: boundary
                .map(|value| value.project_dir.clone())
                .unwrap_or_default(),
            branch: boundary
                .map(|value| value.branch.clone())
                .unwrap_or_default(),
            branches: state.branches,
            expanded: false,
        }
    }
}

#[component]
fn CurrentPagePath(url: String) -> Element {
    if matches!(
        SessionRoute::parse(&url),
        Some(SessionRoute::Session(_) | SessionRoute::Provider { .. })
    ) {
        return rsx! {};
    }
    let file_path = vmux_path::FileUrl::parse(&url).and_then(|file| file.path());
    let git_path = ParsedGitUrl::from(url.as_str()).path;
    let label = if let Some(path) = file_path {
        let normalized = path.to_string_lossy();
        if let Some((_, relative)) = normalized.split_once("/config/knowledge/") {
            format!("vmux://knowledge/{relative}")
        } else {
            let display = vmux_path::DisplayPath::project(path);
            let trimmed = display.trim_end_matches('/');
            let segments: Vec<&str> = trimmed.split('/').filter(|part| !part.is_empty()).collect();
            if segments.len() > 3 {
                format!("…/{}", segments[segments.len() - 3..].join("/"))
            } else {
                trimmed.to_string()
            }
        }
    } else if let Some(path) = git_path {
        let display = vmux_path::DisplayPath::project(path);
        let trimmed = display.trim_end_matches('/');
        let segments: Vec<&str> = trimmed.split('/').filter(|part| !part.is_empty()).collect();
        if segments.len() > 2 {
            format!("…/{}", segments[segments.len() - 2..].join("/"))
        } else {
            trimmed.to_string()
        }
    } else if url.starts_with("vmux://") {
        url.split(['?', '#']).next().unwrap_or(&url).to_string()
    } else {
        url.clone()
    };
    rsx! {
        div { class: "min-w-0 overflow-hidden pl-10 pr-2 pb-1 @max-[12rem]:pl-8 @max-[12rem]:pr-1",
            div { class: "inline-flex max-w-full min-w-0 rounded-md bg-foreground/[0.035] px-1.5 py-0.5 text-[10px] text-muted-foreground", title: label.clone(),
                span { class: "min-w-0 truncate whitespace-nowrap font-mono",
                    "{label}"
                }
            }
        }
    }
}

#[component]
fn ActiveWorkspaceProjectTree(project: ActiveWorkspaceProject, pane_id: u64) -> Element {
    let ActiveWorkspaceProject {
        root,
        children: _,
        choices,
        project_dir,
        branch: current_branch,
        branches,
        expanded: _,
    } = project;
    let mut choosing = use_signal(|| false);
    let mut choosing_branch = use_signal(|| false);
    let mut renaming = use_signal(|| None::<ProjectRow>);
    let mut name_draft = use_signal(String::new);
    let project_key = pane_id;
    let optimistic_project = use_optimistic_map(HashMap::from([(project_key, root.clone())]));
    let branch_key = format!("{pane_id}:{project_dir}");
    let optimistic_branch = use_optimistic_map(HashMap::from([(
        branch_key.clone(),
        current_branch.clone(),
    )]));
    let selected_project = Pending::try_from((optimistic_project, &project_key))
        .map(|pending| pending.expected)
        .unwrap_or_else(|()| root.clone());
    let selected_path = selected_project.path.clone();
    let selected_identity = selected_project.identity_seed().to_string();
    let selected_label = selected_project.label.clone();
    let selected_display_path = selected_project.display_path.clone();
    let selected_branch = Pending::try_from((optimistic_branch, &branch_key))
        .map(|pending| pending.expected)
        .unwrap_or_else(|()| current_branch.clone());
    let current_branch_label = if selected_branch.is_empty() {
        "HEAD".to_string()
    } else {
        selected_branch.clone()
    };
    let mut branch_choices = branches;
    if !selected_branch.is_empty()
        && !branch_choices
            .iter()
            .any(|branch| branch.branch == selected_branch)
    {
        branch_choices.insert(
            0,
            WorkspaceBranch {
                branch: selected_branch.clone(),
                checkout: project_dir.clone(),
                label: String::new(),
            },
        );
    }
    let project_choices = choices;
    rsx! {
        div { class: "relative w-full max-w-full min-w-0 self-stretch overflow-visible",
            div { class: "flex min-w-0 flex-col gap-0.5",
                if let Some(project) = renaming() {
                    input {
                        class: "h-8 min-w-0 rounded-md bg-card px-2 text-ui text-foreground outline-none focus:ring-1 focus:ring-primary/40",
                        value: name_draft(),
                        aria_label: translate("project-rename"),
                        onmounted: move |event| { spawn(async move { let _ = event.data().set_focus(true).await; }); },
                        oninput: move |event| name_draft.set(event.value()),
                        onkeydown: move |event| match event.key() {
                            Key::Enter => {
                                event.prevent_default();
                                if !name_draft().trim().is_empty() {
                                    let _ = send(&ProjectRenameRequest { id: project.identity.clone(), name: name_draft() });
                                    renaming.set(None);
                                }
                            }
                            Key::Escape => { event.prevent_default(); renaming.set(None); }
                            _ => {}
                        },
                    }
                } else {
                LayoutDropdown {
                    id: format!("active-project-{pane_id}"),
                    open: choosing(),
                    dismiss_on_mouseleave: true,
                    class: "w-full min-w-0".to_string(),
                    on_dismiss: move |_| choosing.set(false),
                    SheetSelectorRow {
                        label: selected_label.clone(),
                        title: selected_display_path.clone(),
                        open: choosing(),
                        leading: rsx! { div { class: "flex size-6 shrink-0 items-center justify-center", IdentityOrb {
                            seed: selected_identity,
                            alt: selected_label.clone(),
                            class: "size-4".to_string(),
                        } } },
                        on_hover_open: move |_| {
                            choosing_branch.set(false);
                            choosing.set(true);
                        },
                        on_context_open: move |_| {
                            choosing_branch.set(false);
                            choosing.set(true);
                        },
                        onclick: move |_| {
                            choosing_branch.set(false);
                            choosing.set(true);
                        },
                    }
                    if choosing() {
                        ProjectSelectPopup {
                            projects: project_choices.clone(),
                            selected_path: selected_path.clone(),
                            match_width: true,
                            placement: DropdownPlacement::Right,
                            class: "max-h-64 min-w-0 overflow-y-auto".to_string(),
                            on_pick: move |project: ProjectRow| {
                                choosing.set(false);
                                let _ = OptimisticMap::from((
                                    optimistic_project,
                                    project_key,
                                    root.clone(),
                                    project.clone(),
                                ));
                                if send(&ProjectActivateRequest {
                                    path: project.path,
                                    branch: String::new(),
                                    checkout: String::new(),
                                    pane_id: Some(pane_id),
                                }).is_err() {
                                    let _ = OptimisticMap::from((optimistic_project, &project_key));
                                }
                            },
                            on_add: move |_| {
                                choosing.set(false);
                                let _ = send(&ProjectPickerRequest {
                                    current_dir: String::new(),
                                    pane_id: Some(pane_id),
                                });
                            },
                            on_open_selected: move |project: ProjectRow| {
                                choosing.set(false);
                                let _ = send(&SideSheetProjectPageOpenRequest {
                                    pane_id,
                                    project: Some(vmux_project::ProjectId(project.identity)),
                                });
                            },
                            on_rename_selected: move |project: ProjectRow| {
                                choosing.set(false);
                                name_draft.set(project.label.clone());
                                renaming.set(Some(project));
                            },
                            on_open_all: move |_| {
                                choosing.set(false);
                                let _ = send(&SideSheetProjectPageOpenRequest {
                                    pane_id,
                                    project: None,
                                });
                            },
                            on_remove_selected: move |project: ProjectRow| {
                                choosing.set(false);
                                let _ = send(&ProjectRemoveRequest {
                                    id: project.identity,
                                });
                            },
                        }
                    }
                }
                }
                if !selected_branch.is_empty() || !branch_choices.is_empty() {
                        LayoutDropdown {
                            id: format!("active-branch-{pane_id}"),
                            open: choosing_branch(),
                            dismiss_on_mouseleave: true,
                            class: "w-full min-w-0".to_string(),
                            on_dismiss: move |_| choosing_branch.set(false),
                            SheetSelectorRow {
                                label: current_branch_label.clone(),
                                title: current_branch_label.clone(),
                                open: choosing_branch(),
                                label_class: "font-mono font-normal".to_string(),
                                leading: rsx! { div { class: "flex size-6 shrink-0 items-center justify-center", IdentityOrb {
                                    seed: selected_branch.clone(), alt: selected_branch.clone(), class: "size-4".to_string(),
                                } } },
                                on_hover_open: move |_| {
                                    choosing.set(false);
                                    choosing_branch.set(true);
                                },
                                onclick: move |_| {
                                    choosing.set(false);
                                    choosing_branch.set(true);
                                },
                            }
                            if choosing_branch() {
                                DropdownPopup { match_width: true, placement: DropdownPlacement::Right, class: "max-h-64 min-w-0 overflow-y-auto p-1",
                                    for branch in branch_choices {
                                        {
                                            let branch_name = branch.branch.clone();
                                            let checkout = branch.checkout.clone();
                                            let project_path = project_dir.clone();
                                            let observed_branch = current_branch.clone();
                                            let optimistic_key = branch_key.clone();
                                            let selected = branch_name == selected_branch;
                                            rsx! {
                                                ActiveWorkspaceBranchChoice {
                                                    key: "{branch.branch}",
                                                    branch,
                                                    selected,
                                                    on_pick: move |_| {
                                                        choosing_branch.set(false);
                                                        if selected {
                                                            return;
                                                        }
                                                        let _ = OptimisticMap::from((
                                                            optimistic_branch,
                                                            optimistic_key.clone(),
                                                            observed_branch.clone(),
                                                            branch_name.clone(),
                                                        ));
                                                        if send(&ProjectActivateRequest {
                                                            path: project_path.clone(),
                                                            branch: branch_name.clone(),
                                                            checkout: checkout.clone(),
                                                            pane_id: Some(pane_id),
                                                        }).is_err() {
                                                            let _ = OptimisticMap::from((optimistic_branch, &optimistic_key));
                                                        }
                                                    },
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                }
            }

        }
    }
}

#[component]
fn ActiveWorkspaceBranchChoice(
    branch: WorkspaceBranch,
    selected: bool,
    on_pick: EventHandler<()>,
) -> Element {
    rsx! {
        button {
            r#type: "button",
            class: "flex w-full min-w-0 items-center gap-2 rounded-md px-2 py-1.5 text-left text-muted-foreground hover:bg-foreground/[0.05] hover:text-foreground",
            onclick: move |_| on_pick.call(()),
            IdentityOrb { seed: branch.branch.clone(), alt: branch.branch.clone(), class: "size-3.5".to_string() }
            span { class: "min-w-0 flex-1 truncate font-mono text-[10px]", "{branch.branch}" }
            if !branch.label.is_empty() {
                span { class: "max-w-24 truncate text-[9px] text-muted-foreground", "{branch.label}" }
            }
            if selected {
                LineIconView { icon: LineIcon::Check, class: "ml-auto size-3.5 shrink-0" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;
    use vmux_ui::transport::HostBinding;

    #[component]
    fn Controls(url: String) -> Element {
        let layout = LayoutUi::from(());
        use_context_provider(|| layout);
        rsx! { ActiveSessionPanel {
            session: ActiveSession {
                page: crate::event::StackNode { id: 1, agent_id: None, title: "Page".into(), url, icon: Default::default(), is_active: true, is_loading: false, is_dirty: false, bg_color: None },
                task: None, agent: None, project: None, boundary: None, pane_id: 10,
            }
        } }
    }

    #[test]
    fn pages_without_an_assigned_workspace_keep_the_project_selector() {
        for url in [
            "vmux://projects/github.com/vmux-ai/vmux-cloud",
            "vmux://start/",
            "vmux://error/",
        ] {
            let mut dom = VirtualDom::new_with_props(Controls, ControlsProps { url: url.into() });
            dom.provide_root_context(HostBinding::default());
            dom.rebuild_in_place();
            let html = dioxus_ssr::render(&dom);
            assert!(html.contains(&translate("agent-project-select")), "{url}");
        }
    }

    #[test]
    fn current_page_path_renders_clean_ltr_labels_and_strips_vmux_query() {
        let mut file_dom = VirtualDom::new_with_props(
            Controls,
            ControlsProps {
                url: "file:///tmp/vmux-demo-shot/projects/pulse-api/src/router.rs".into(),
            },
        );
        file_dom.provide_root_context(HostBinding::default());
        file_dom.rebuild_in_place();
        let file_html = dioxus_ssr::render(&file_dom);
        assert!(
            file_html.contains(">…/pulse-api/src/router.rs<")
                && !file_html.contains("truncate-fade-start"),
            "deep file path pill should show tail segments cleanly without RTL fade or temp prefix: {file_html}"
        );

        let mut vmux_dom = VirtualDom::new_with_props(
            Controls,
            ControlsProps {
                url: "vmux://sql/?query=SELECT%201&run=1".into(),
            },
        );
        vmux_dom.provide_root_context(HostBinding::default());
        vmux_dom.rebuild_in_place();
        let vmux_html = dioxus_ssr::render(&vmux_dom);
        assert!(
            vmux_html.contains(">vmux://sql/<") && !vmux_html.contains("truncate-fade-start"),
            "vmux:// pill should strip query params and stay LTR: {vmux_html}"
        );

        let mut git_dom = VirtualDom::new_with_props(
            Controls,
            ControlsProps {
                url: "git:///private/tmp/vmux-demo-shot/projects/pulse-api?view=branch-changes"
                    .into(),
            },
        );
        git_dom.provide_root_context(HostBinding::default());
        git_dom.rebuild_in_place();
        let git_html = dioxus_ssr::render(&git_dom);
        assert!(
            git_html.contains(">…/projects/pulse-api<")
                && !git_html.contains("truncate-fade-start"),
            "git:// repo pill should show last two segments cleanly: {git_html}"
        );
    }
}

use std::path::Path;

use dioxus::prelude::*;
use vmux_api::address::{AddressCrumb, AddressIntent, AddressOption, PageAddress};
use vmux_git::event::{RepositorySummary, RepositorySummaryRequest, RepositorySummaryUiState};
use vmux_session::StageSummary;
use vmux_session::state::SessionScopeUiState;
use vmux_ui::components::manager::{ManagerPage, ManagerView, ManagerViewToggle, WorkspaceLayout};
use vmux_ui::components::page::PageContent;
use vmux_ui::components::page_address::{PageBreadcrumbs, PageToolbar, ToolbarControl};
use vmux_ui::components::skeleton::Skeleton;
use vmux_ui::hooks::use_ui_state;
use vmux_ui::i18n::translate;
use vmux_ui::icon::{GitSymbol, GitSymbolView, LineIcon, LineIconView};
use vmux_ui::navigation::PageNavigation;

use super::ProjectPath;
use crate::project::{ProjectDetailView, ProjectEntry};
use crate::ui::project_form::ProjectEditor;

#[component]
pub(in crate::ui) fn ProjectDashboard(detail: ProjectDetailView) -> Element {
    let mut synced_id = use_signal(|| detail.id.0.clone());
    let mut editing = use_signal(|| false);
    if *synced_id.peek() != detail.id.0 {
        editing.set(false);
        synced_id.set(detail.id.0.clone());
    }
    let entry = ProjectEntry {
        id: detail.id.clone(),
        url: detail.id.0.clone(),
        name: detail.name.clone(),
        path: detail.path.clone(),
        repository: detail.repository.clone(),
        revision: detail.revision,
        ..Default::default()
    };
    let mut options = Vec::new();
    for project in detail.choices {
        if project.url.is_empty() {
            continue;
        }
        let identity = project.identity_seed().to_string();
        options.push(AddressOption {
            label: project.name,
            title: project.path,
            identity,
            intent: Some(AddressIntent::Navigate { url: project.url }),
            ..Default::default()
        });
    }
    let project_identity = if detail.identity.is_empty() {
        detail.path.clone()
    } else {
        detail.identity
    };
    let root = detail.path;
    let project_name = detail.name;
    let project_route = detail.id.0;
    let start_url = "vmux://start/".to_string();
    let address = PageAddress {
        current: AddressOption {
            label_key: "layout-projects".into(),
            icon: Some(vmux_api::BuiltinIcon::Project),
            intent: Some(AddressIntent::Navigate {
                url: crate::project::ProjectRoute::ROOT.to_string(),
            }),
            ..Default::default()
        },
        fixed: vec![AddressCrumb {
            entry: AddressOption {
                label: project_name.clone(),
                title: root.clone(),
                identity: project_identity,
                intent: Some(AddressIntent::Navigate {
                    url: try_consume_context::<vmux_ecs::PageMetadata>()
                        .map(|metadata| metadata.url)
                        .unwrap_or_else(|| project_route.clone()),
                }),
                ..Default::default()
            },
            options,
            pending: detail.choices_pending,
            active: true,
            ..Default::default()
        }],
        ..Default::default()
    };

    rsx! {
        ManagerPage {
            PageBreadcrumbs { state: address }
            WorkspaceLayout {
                show_sidebar: false,
                toolbar: rsx! {
                    PageToolbar { controls: vec![
                        ToolbarControl::button(translate("project-edit"), move |_| editing.set(true)).icon(LineIcon::Pencil),
                        ToolbarControl::button(translate("sessions-start"), move |_| PageNavigation::replace(start_url.clone())).icon(LineIcon::MessagesRound).primary(),
                    ] }
                },
                PageContent { content_class: "mx-auto flex w-full max-w-5xl flex-col gap-5".to_string(),
                    ProjectSessionsPanel {}
                    div { class: "grid grid-cols-1 gap-5 md:grid-cols-2",
                        ProjectGitPanel { root: root.clone() }
                        ProjectCode { root: root.clone(), name: project_name.clone() }
                    }
                }
            }
        }
        if editing() { ProjectEditor { entry: Some(entry), onclose: move |_| editing.set(false) } }
    }
}

#[component]
fn ProjectSessionsPanel() -> Element {
    let sessions = use_ui_state::<SessionScopeUiState>();
    let projection = sessions.use_selector(|state| ProjectSessionList {
        groups: state.groups.clone(),
        stages: state.stages.clone(),
        visible: state.visible_count,
    });
    rsx! { ProjectSessions { projection: projection() } }
}

#[derive(Clone, Default, PartialEq)]
pub(super) struct ProjectSessionList {
    pub(super) groups: Vec<vmux_session::manager::StageGroup>,
    pub(super) visible: usize,
    pub(super) stages: Vec<StageSummary>,
}

#[component]
pub(super) fn ProjectSessions(projection: ProjectSessionList) -> Element {
    let mut view = use_signal(ManagerView::default);
    let selected_view = view();
    let visible = projection.visible;
    rsx! {
        ProjectSection {
            title: translate("sessions-title"),
            count: visible,
            actions: rsx! {
                if visible > 0 {
                    ManagerViewToggle {
                        view: selected_view,
                        list_label: translate("tools-view-list"),
                        grid_label: translate("sessions-view-board"),
                        grid_icon: LineIcon::Columns3,
                        onchange: move |next| view.set(next),
                    }
                }
            },
            if visible == 0 {
                div { class: "flex min-h-20 items-center justify-center px-3 text-xs text-muted-foreground",
                    {translate("sessions-inbox-empty")}
                }
            } else {
                vmux_session::ui::SessionCollection {
                    groups: projection.groups,
                    stages: projection.stages,
                    view: selected_view,
                    preview: Some(5),
                }
            }
        }
    }
}

#[component]
fn ProjectGitPanel(root: String) -> Element {
    let state = use_ui_state::<RepositorySummaryUiState>().state;
    let query_root = root.clone();
    let revision =
        vmux_ui::transport::HostBinding::current().map_or(0, |host| host.navigation_revision());
    use_effect(use_reactive!(|(query_root, revision)| {
        let _ = revision;
        let _ = vmux_ui::hooks::DeferredSend::new(&RepositorySummaryRequest {
            roots: vec![query_root.clone()],
        })
        .send();
    }));
    use_drop(move || {
        let _ = vmux_ui::hooks::DeferredSend::new(&RepositorySummaryRequest { roots: Vec::new() })
            .send();
    });
    let state = state.read();
    let result = state
        .repositories
        .iter()
        .find(|result| ProjectPath::same(&result.root, &root));
    rsx! { ProjectGit {
        root,
        repository: result.and_then(|result| result.summary.clone()),
        loading: result.is_none_or(|result| result.loading),
    } }
}

#[component]
fn ProjectGit(root: String, repository: Option<RepositorySummary>, loading: bool) -> Element {
    let git_url = vmux_git::GitUrl::from_path(Path::new(&root));
    rsx! {
        ProjectSection { title: translate("git-title"), count: repository.as_ref().map(|repository| repository.changed_files as usize).unwrap_or_default(),
            if let Some(repository) = repository {
                button {
                    r#type: "button",
                    class: "group flex w-full min-w-0 items-center gap-3 rounded-md px-3 py-3 text-left hover:bg-foreground/[0.035]",
                    onclick: move |_| {
                        if let Some(url) = git_url.clone() {
                            PageNavigation::replace(url);
                        }
                    },
                    GitSymbolView { symbol: GitSymbol::Repository, class: "size-4 shrink-0 text-muted-foreground".to_string() }
                    div { class: "min-w-0 flex-1",
                        div { class: "flex min-w-0 items-center gap-2",
                            span { class: "truncate text-xs font-medium", "{repository.name}" }
                            span { class: "truncate font-mono text-[10px] text-muted-foreground", "{repository.branch}" }
                        }
                        div { class: "mt-1 flex flex-wrap items-center gap-x-3 gap-y-1 text-[10px] text-muted-foreground",
                            span { {format!("{} {}", repository.changed_files, translate("git-changes"))} }
                            if repository.ahead > 0 {
                                span { class: "inline-flex items-center gap-1",
                                    LineIconView { icon: LineIcon::ArrowUp, class: "size-3".to_string() }
                                    "{repository.ahead}"
                                }
                            }
                            if repository.behind > 0 {
                                span { class: "inline-flex items-center gap-1",
                                    LineIconView { icon: LineIcon::ArrowDown, class: "size-3".to_string() }
                                    "{repository.behind}"
                                }
                            }
                        }
                    }
                    LineIconView { icon: LineIcon::ChevronDown, class: "size-3.5 -rotate-90 shrink-0 text-muted-foreground opacity-0 transition-opacity group-hover:opacity-100".to_string() }
                }
            } else if loading {
                div { class: "flex min-h-20 items-center gap-3 px-3",
                    GitSymbolView { symbol: GitSymbol::Repository, class: "size-4 shrink-0 text-muted-foreground".to_string() }
                    div { class: "min-w-0 flex-1 space-y-2",
                        Skeleton { class: "h-3 w-32 bg-foreground/[0.07]" }
                        Skeleton { class: "h-2.5 w-48 max-w-full bg-foreground/[0.045]" }
                    }
                }
            } else {
                div { class: "flex min-h-20 items-center gap-3 px-3 text-xs text-muted-foreground",
                    GitSymbolView { symbol: GitSymbol::Repository, class: "size-4 shrink-0".to_string() }
                    {translate("git-no-repository")}
                }
            }
        }
    }
}

#[component]
fn ProjectCode(root: String, name: String) -> Element {
    let url = format!(
        "{}?vmux-entry=1",
        vmux_path::FileUrl::from_path(Path::new(&root), None, None, None)
    );
    rsx! {
        ProjectSection { title: translate("editor-editor"), count: 0,
            a {
                href: url.clone(),
                class: "group flex min-h-20 w-full min-w-0 items-center gap-3 rounded-md px-3 py-3 hover:bg-foreground/[0.035]",
                onclick: move |event: MouseEvent| {
                    event.prevent_default();
                    PageNavigation::click(url.clone(), &event);
                },
                vmux_ui::icon::BuiltinIconView {
                    icon: vmux_api::BuiltinIcon::Code,
                    class: "size-4 shrink-0 text-muted-foreground".to_string(),
                }
                div { class: "min-w-0 flex-1",
                    div { class: "truncate text-xs font-medium", "{name}" }
                    div { class: "mt-1 truncate text-[10px] text-muted-foreground", "{root}" }
                }
                LineIconView {
                    icon: LineIcon::ChevronDown,
                    class: "size-3.5 -rotate-90 shrink-0 text-muted-foreground opacity-0 transition-opacity group-hover:opacity-100".to_string(),
                }
            }
        }
    }
}

#[component]
fn ProjectSection(
    title: String,
    count: usize,
    #[props(default = rsx! {})] actions: Element,
    children: Element,
) -> Element {
    rsx! {
        section { class: "overflow-hidden rounded-lg",
            header { class: "flex h-10 items-center gap-2 px-3",
                h2 { class: "truncate text-xs font-semibold", "{title}" }
                if count > 0 {
                    span { class: "text-[10px] tabular-nums text-muted-foreground", "{count}" }
                }
                div { class: "ml-auto flex shrink-0 items-center gap-1", {actions} }
            }
            {children}
        }
    }
}

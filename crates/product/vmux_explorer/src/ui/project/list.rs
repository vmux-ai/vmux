use dioxus::prelude::*;
use url::form_urlencoded;
use vmux_project::contract::{
    ProjectActionMenuRequest, ProjectArchiveRequest, ProjectCatalogView,
    ProjectCollectionViewRequest, ProjectDeleteConfirmRequest, ProjectDeleteRequest, ProjectEntry,
    ProjectFormOpenRequest, ProjectFormUiState,
};
use vmux_ui::components::avatar::IdentityOrb;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::dialog::ConfirmDialog;
use vmux_ui::components::dropdown::{Dropdown, DropdownAlign, DropdownPopup};
use vmux_ui::components::manager::{
    ManagerAddButton, ManagerCollection, ManagerEmpty, ManagerFilterSearch, ManagerGridSize,
    ManagerList, ManagerPage, ManagerSidebarItem, ManagerSkeleton, ManagerView, WorkspaceLayout,
};
use vmux_ui::components::page_address::{PageToolbar, ToolbarControl, ToolbarViewControls};
use vmux_ui::components::tooltip::Tooltip;
use vmux_ui::hooks::{CollectionController, send, use_collection_controller, use_ui_state};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView};
use vmux_ui::navigation::PageNavigation;

use crate::ui::project_form::ProjectEditor;
use crate::ui::project_manager::{
    ProjectFilter, ProjectFilterCountFn, ProjectFilterMenu, ProjectPresentation, ViewPreference,
};

#[component]
pub(super) fn ProjectList(
    #[props(default)] view: Option<ProjectCatalogView>,
    #[props(default)] error: String,
    collection_view: vmux_ecs::CollectionView,
) -> Element {
    let entries = view
        .as_ref()
        .map(|view| view.entries.clone())
        .unwrap_or_default();
    let pending = view.as_ref().is_some_and(|view| view.operation_pending);
    let form = use_ui_state::<ProjectFormUiState>().state;
    let form_open = form.read().open;
    let controls = use_collection_controller::<ProjectFilter>(ManagerView::from(ViewPreference(
        collection_view,
    )));
    let filters = (controls.filters)();
    let presentation = ProjectPresentation::from((
        entries.as_slice(),
        (controls.query)().as_str(),
        filters.as_slice(),
    ));
    rsx! {
        ManagerPage {
            WorkspaceLayout {
                search: rsx! { ProjectSearch { entries: entries.clone(), presentation: presentation.clone(), controls } },
                show_sidebar: entries.iter().any(|entry| entry.archived),
                toolbar: rsx! {
                    ProjectManagerActions {
                        entries: entries.clone(), presentation: presentation.clone(), controls, pending,
                    }
                },
                sidebar: rsx! { ProjectCategories { entries: entries.clone(), controls } },
                ManagerList {
                    if view.is_none() && error.is_empty() {
                        ManagerSkeleton {}
                    } else if !error.is_empty() {
                        ManagerEmpty { title: error, detail: String::new() }
                    } else if entries.is_empty() {
                        ManagerEmpty {
                            title: translate("agent-project-none"),
                            detail: translate("project-empty-description"),
                            actions: rsx! { ProjectAdd { pending } },
                        }
                    } else if presentation.entries.is_empty() {
                        ManagerEmpty {
                            title: translate("agent-project-none"),
                            detail: (controls.query)(),
                        }
                    } else {
                        ManagerCollection { view: (controls.view)(), grid_size: ManagerGridSize::Comfortable,
                            for entry in presentation.entries {
                                ProjectItem {
                                    key: "project-{entry.path}",
                                    entry: entry.clone(),
                                    view: (controls.view)(),
                                }
                            }
                        }
                    }
                }
            }
        }
        if form_open { ProjectEditor {} }
    }
}

#[component]
fn ProjectManagerActions(
    entries: Vec<ProjectEntry>,
    presentation: ProjectPresentation,
    mut controls: CollectionController<ProjectFilter>,
    pending: bool,
) -> Element {
    let mut toolbar = Vec::new();
    for (index, filter) in presentation.selected_filters.iter().enumerate() {
        toolbar.push(ToolbarControl {
            icon: Some(LineIcon::X),
            show_label: true,
            ..ToolbarControl::from((filter.label.clone(), move |_| {
                let mut filters = controls.filters.write();
                if index < filters.len() {
                    filters.remove(index);
                }
            }))
        });
    }
    if !entries.is_empty() {
        toolbar.extend(
            ToolbarViewControls::from((
                (controls.view)(),
                translate("tools-view-list"),
                translate("tools-view-grid"),
                move |view| {
                    controls.view.set(view);
                    let request: ProjectCollectionViewRequest = ViewPreference::from(view).into();
                    let _ = send(&request);
                },
            ))
            .0,
        );
    }
    rsx! {
        ProjectAdd { pending, toolbar: Some(toolbar) }
    }
}

#[component]
fn ProjectSearch(
    entries: Vec<ProjectEntry>,
    presentation: ProjectPresentation,
    mut controls: CollectionController<ProjectFilter>,
) -> Element {
    rsx! {
        ManagerFilterSearch {
            value: (controls.query)(),
            placeholder: translate("layout-projects"),
            filter_open: presentation.filter_requested,
            onsearch: move |query| controls.query.set(query),
            onkeydown: move |event: KeyboardEvent| {
                if event.key() == Key::Backspace && (controls.query)().is_empty() {
                    controls.filters.write().pop();
                }
            },
            on_filter_toggle: move |_| {
                if (controls.query)().starts_with('#') {
                    controls.query.set(String::new());
                } else {
                    controls.query.set("#".to_string());
                }
            },
            on_filter_dismiss: move |_| controls.query.set(String::new()),
            ProjectFilterMenu {
                entries,
                needle: presentation.filter_needle,
                onselect: move |filter| {
                    let mut selected = controls.filters.write();
                    selected.clear();
                    selected.push(filter);
                    controls.query.set(String::new());
                },
            }
        }
    }
}

#[component]
fn ProjectCategories(
    entries: Vec<ProjectEntry>,
    mut controls: CollectionController<ProjectFilter>,
) -> Element {
    let selected = (controls.filters)().first().copied();
    let filter = ProjectFilter::Archived;
    let count = ProjectFilterCountFn::from(filter)(&entries);
    rsx! {
        if count > 0 {
            ManagerSidebarItem {
                label: String::from(filter),
                count,
                selected: selected == Some(filter),
                icon: LineIcon::Archive,
                onclick: move |_| {
                    let mut filters = controls.filters.write();
                    filters.clear();
                    filters.push(filter);
                },
            }
        }
    }
}

#[component]
fn ProjectItem(entry: ProjectEntry, view: ManagerView) -> Element {
    let url = entry.url.clone();
    let class = if view == ManagerView::Grid {
        "group flex min-w-0 flex-col gap-3 rounded-lg bg-foreground/[0.025] p-3"
    } else {
        "group flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1.5 rounded-md px-2 py-3 hover:bg-foreground/[0.025] sm:flex-nowrap"
    };
    rsx! {
        article { class,
            div { class: "flex min-w-0 flex-1 items-center gap-3",
                IdentityOrb { seed: <&str>::from(&entry).to_string(), alt: entry.name.clone(), class: "size-6 shrink-0".to_string() }
                a { href: url.clone(), class: "min-w-0 flex-1 hover:text-primary",
                    onclick: move |event: MouseEvent| { event.prevent_default(); let () = PageNavigation::from((url.clone(), &event)).into(); },
                    div { class: "truncate text-sm font-medium text-foreground", "{entry.name}" }
                    div { class: "mt-0.5 truncate text-[11px] text-muted-foreground", "{entry.source}" }
                }
                if view == ManagerView::Grid { ProjectActions { entry: entry.clone() } }
            }
            div { class: "flex shrink-0 flex-wrap items-center gap-4 text-xs text-muted-foreground",
                ProjectMeta { entry: entry.clone() }
                if view == ManagerView::List { ProjectActions { entry: entry.clone() } }
            }
        }
    }
}

#[component]
fn ProjectMeta(entry: ProjectEntry) -> Element {
    rsx! {
        if entry.archived {
            span { class: "text-[11px] text-muted-foreground", {translate("project-archived")} }
        }
        if entry.ongoing_sessions > 0 {
            ProjectSessionLink { project: entry.path.clone(), status: "current", count: entry.ongoing_sessions, label: translate("session-stage-active") }
        }
        if entry.stale_sessions > 0 {
            ProjectSessionLink { project: entry.path.clone(), status: "stale", count: entry.stale_sessions, label: translate("sessions-stale") }
        }
        if entry.ongoing_sessions == 0 && entry.stale_sessions == 0 {
            ProjectSessionLink { project: entry.path, status: "", count: 0, label: translate("sessions-title") }
        }
    }
}

#[component]
fn ProjectSessionLink(project: String, status: String, count: u32, label: String) -> Element {
    let mut query = form_urlencoded::Serializer::new(String::new());
    if !project.is_empty() {
        query.append_pair("project", &project);
    }
    if !status.is_empty() {
        query.append_pair("status", &status);
    }
    let query = query.finish();
    let url = if query.is_empty() {
        "vmux://sessions/inbox".to_string()
    } else {
        format!("vmux://sessions/inbox?{query}")
    };
    rsx! {
        a { href: url.clone(), class: "flex items-center gap-1.5 rounded-md py-1 text-xs text-muted-foreground transition-colors hover:text-primary hover:underline",
            onclick: move |event: MouseEvent| { event.prevent_default(); event.stop_propagation(); let () = PageNavigation::from((url.clone(), &event)).into(); },
            span { class: "tabular-nums text-foreground/80", "{count}" }
            span { "{label}" }
            LineIconView { icon: LineIcon::ChevronDown, class: "size-3 -rotate-90 shrink-0 opacity-60" }
        }
    }
}

#[component]
fn ProjectActions(entry: ProjectEntry) -> Element {
    let form = use_ui_state::<ProjectFormUiState>().state;
    let open = form.read().menu_open.as_deref() == Some(entry.url.as_str());
    let confirm_open = form.read().confirm_delete.as_deref() == Some(entry.url.as_str());
    let archived = entry.archived;
    let archive_label = if archived {
        translate("project-restore")
    } else {
        translate("common-archive")
    };
    let toggle_url = entry.url.clone();
    let resume_url = entry.url.clone();
    let edit_entry = entry.clone();
    let archive_url = entry.url.clone();
    let confirm_url = entry.url.clone();
    let delete_url = entry.url.clone();
    let name = entry.name.clone();
    rsx! {
        Dropdown {
            open,
            class: "shrink-0".to_string(),
            on_dismiss: move |_| {
                let _ = send(&ProjectActionMenuRequest { url: None });
            },
            Tooltip { label: translate("sessions-actions"),
                button {
                    r#type: "button",
                    class: if open {
                        "flex size-7 items-center justify-center rounded-md bg-foreground/[0.08] text-foreground"
                    } else {
                        "flex size-7 items-center justify-center rounded-md text-muted-foreground opacity-0 transition-all hover:bg-foreground/[0.08] hover:text-foreground group-hover:opacity-100 focus-visible:opacity-100"
                    },
                    aria_label: translate("sessions-actions"),
                    onclick: move |event| {
                        event.stop_propagation();
                        let next = (!open).then(|| toggle_url.clone());
                        let _ = send(&ProjectActionMenuRequest { url: next });
                    },
                    LineIconView { icon: LineIcon::Ellipsis, class: "size-3.5".to_string() }
                }
            }
            if open {
                DropdownPopup {
                    align: DropdownAlign::End,
                    class: "w-40 p-1",
                    onclick: move |event: MouseEvent| event.stop_propagation(),
                    ProjectActionMenuItem {
                        icon: LineIcon::MessagesRound,
                        label: translate("sessions-resume"),
                        danger: false,
                        onclick: move |_| {
                            let _ = send(&ProjectActionMenuRequest { url: None });
                            let () = PageNavigation::from(resume_url.clone()).into();
                        },
                    }
                    ProjectActionMenuItem {
                        icon: LineIcon::Pencil,
                        label: translate("project-edit"),
                        danger: false,
                        onclick: move |_| {
                            let _ = send(&ProjectFormOpenRequest { project: Some(edit_entry.clone()) });
                        },
                    }
                    ProjectActionMenuItem {
                        icon: if archived { LineIcon::RotateCcw } else { LineIcon::Archive },
                        label: archive_label.clone(),
                        danger: false,
                        onclick: move |_| {
                            let _ = send(&ProjectActionMenuRequest { url: None });
                            let _ = send(&ProjectArchiveRequest {
                                url: archive_url.clone(),
                                archived: !archived,
                            });
                        },
                    }
                    ProjectActionMenuItem {
                        icon: LineIcon::Trash,
                        label: translate("common-delete"),
                        danger: true,
                        onclick: move |_| {
                            let _ = send(&ProjectDeleteConfirmRequest { url: Some(confirm_url.clone()) });
                        },
                    }
                }
            }
        }
        ConfirmDialog {
            open: confirm_open,
            title: translate("common-delete"),
            description: translate_with(
                "editor-delete-confirm",
                &[("name", TranslationValue::String(&name))],
            ),
            on_confirm: move |_| {
                let _ = send(&ProjectDeleteConfirmRequest { url: None });
                let _ = send(&ProjectDeleteRequest { url: delete_url.clone() });
            },
            on_cancel: move |_| {
                let _ = send(&ProjectDeleteConfirmRequest { url: None });
            },
        }
    }
}

#[component]
fn ProjectActionMenuItem(
    icon: LineIcon,
    label: String,
    danger: bool,
    onclick: EventHandler<MouseEvent>,
) -> Element {
    let class = if danger {
        "flex h-8 w-full items-center gap-2 rounded-md px-2 text-left text-[11px] text-destructive hover:bg-destructive/10"
    } else {
        "flex h-8 w-full items-center gap-2 rounded-md px-2 text-left text-[11px] text-foreground/80 hover:bg-foreground/[0.06] hover:text-foreground"
    };
    rsx! {
        button {
            r#type: "button",
            class,
            onclick: move |event| onclick.call(event),
            LineIconView { icon, class: "size-3.5 shrink-0".to_string() }
            span { class: "truncate", "{label}" }
        }
    }
}

#[component]
fn ProjectAdd(
    pending: bool,
    #[props(default)] compact: bool,
    #[props(default)] toolbar: Option<Vec<ToolbarControl>>,
) -> Element {
    let form = use_ui_state::<ProjectFormUiState>().state;
    let active = form.read().open && form.read().editing.is_none();
    rsx! {
        if let Some(mut controls) = toolbar {
            {
                controls.push(ToolbarControl {
                    icon: Some(LineIcon::Plus),
                    disabled: pending,
                    ..ToolbarControl::from((translate("common-add"), move |_| {
                        let _ = send(&ProjectFormOpenRequest { project: None });
                    }))
                });
                rsx! { PageToolbar { controls } }
            }
        } else if compact {
            ManagerAddButton {
                label: translate("common-add"),
                disabled: pending,
                active,
                onclick: move |_| {
                    let _ = send(&ProjectFormOpenRequest { project: None });
                },
            }
        } else {
            Button {
                variant: ButtonVariant::Primary,
                size: ButtonSize::Sm,
                disabled: pending,
                onclick: move |_| {
                    let _ = send(&ProjectFormOpenRequest { project: None });
                },
                LineIconView { icon: LineIcon::Plus, class: "size-3.5" }
                {translate("common-add")}
            }
        }
    }
}

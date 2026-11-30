use dioxus::prelude::*;
use vmux_ui::components::alert_dialog::{
    AlertDialogAction, AlertDialogActions, AlertDialogCancel, AlertDialogContent,
    AlertDialogDescription, AlertDialogRoot, AlertDialogTitle,
};
use vmux_ui::components::avatar::IdentityOrb;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::dropdown::{Dropdown, DropdownAlign, DropdownPopup};
use vmux_ui::components::manager::{
    ManagerAddButton, ManagerCollection, ManagerEmpty, ManagerGridSize, ManagerList, ManagerPage,
    ManagerSidebarItem, ManagerSkeleton, ManagerView, WorkspaceLayout,
};
use vmux_ui::components::page_address::{PageToolbar, ToolbarControl};
use vmux_ui::components::tooltip::Tooltip;
use vmux_ui::hooks::{CollectionController, send, use_collection_controller};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView};
use vmux_ui::navigation::{NavigationGesture, PageNavigation};

use crate::project::{
    ProjectArchiveRequest, ProjectCatalogView, ProjectCollectionViewRequest, ProjectDeleteRequest,
    ProjectEntry,
};
use crate::ui::project_form::ProjectEditor;
use crate::ui::project_manager::{
    ProjectFilter, ProjectFilterMenu, ProjectPresentation, ViewPreference,
};

#[component]
pub(in crate::ui) fn ProjectList(
    #[props(default)] view: Option<ProjectCatalogView>,
    #[props(default)] error: String,
    collection_view: vmux_ecs::CollectionView,
) -> Element {
    let entries = view
        .as_ref()
        .map(|view| view.entries.clone())
        .unwrap_or_default();
    let pending = view.as_ref().is_some_and(|view| view.operation_pending);
    let controls =
        use_collection_controller::<ProjectFilter>(ViewPreference::manager(collection_view));
    let filters = controls.filters();
    let presentation = ProjectPresentation::new(&entries, &controls.query(), &filters);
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
                            detail: controls.query(),
                        }
                    } else {
                        ManagerCollection { view: controls.view(), grid_size: ManagerGridSize::Comfortable,
                            for entry in presentation.entries {
                                ProjectItem {
                                    key: "project-{entry.path}",
                                    entry: entry.clone(),
                                    view: controls.view(),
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
fn ProjectManagerActions(
    entries: Vec<ProjectEntry>,
    presentation: ProjectPresentation,
    controls: CollectionController<ProjectFilter>,
    pending: bool,
) -> Element {
    let mut toolbar = Vec::new();
    for (index, filter) in presentation.selected_filters.iter().enumerate() {
        toolbar.push(
            ToolbarControl::button(filter.label.clone(), move |_| controls.remove_filter(index))
                .icon(LineIcon::X)
                .text(),
        );
    }
    if !entries.is_empty() {
        toolbar.extend(ToolbarControl::view(
            controls.view(),
            translate("tools-view-list"),
            translate("tools-view-grid"),
            move |view| {
                controls.set_view(view);
                let request: ProjectCollectionViewRequest = ViewPreference::request(view);
                let _ = send(&request);
            },
        ));
    }
    rsx! {
        ProjectAdd { pending, toolbar: Some(toolbar) }
    }
}

#[component]
fn ProjectSearch(
    entries: Vec<ProjectEntry>,
    presentation: ProjectPresentation,
    controls: CollectionController<ProjectFilter>,
) -> Element {
    rsx! {
        Dropdown { open: presentation.filter_requested, keyboard_navigation: true, on_dismiss: move |_| controls.dismiss_filter(),
            vmux_ui::components::manager::ManagerSearchRow {
                vmux_ui::components::manager::ManagerSearch {
                    value: controls.query(), placeholder: translate("layout-projects"),
                    onsearch: move |query| controls.set_query(query),
                    onkeydown: move |event: KeyboardEvent| {
                        if event.key() == Key::Backspace && controls.query().is_empty() { controls.pop_filter(); }
                    },
                    suffix: rsx! { vmux_ui::components::filter::FilterTrigger {
                        active: presentation.filter_requested, label: translate("common-filter"),
                        onclick: move |_| controls.toggle_filter(),
                    } },
                }
            }
            if presentation.filter_requested {
            DropdownPopup { class: "w-72 p-0",
                ProjectFilterMenu {
                    entries, needle: presentation.filter_needle,
                    onselect: move |filter| {
                        controls.update_filters(|filters| ProjectFilter::select(filters, Some(filter)));
                        controls.dismiss_filter();
                    },
                }
            }
            }
        }
    }
}

#[component]
fn ProjectCategories(
    entries: Vec<ProjectEntry>,
    controls: CollectionController<ProjectFilter>,
) -> Element {
    let selected = ProjectFilter::selected(&controls.filters());
    let filter = ProjectFilter::Archived;
    rsx! {
        if filter.count(&entries) > 0 {
            ManagerSidebarItem {
                label: filter.label(),
                count: filter.count(&entries),
                selected: selected == Some(filter),
                icon: LineIcon::Archive,
                onclick: move |_| {
                    controls.update_filters(|filters| {
                        ProjectFilter::select(filters, Some(filter));
                    });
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
        "group flex min-w-0 items-center gap-3 rounded-md px-2 py-3 hover:bg-foreground/[0.025]"
    };
    rsx! {
        article { class,
            div { class: "flex min-w-0 flex-1 items-center gap-3",
                IdentityOrb { seed: entry.identity_seed().to_string(), alt: entry.name.clone(), class: "size-6 shrink-0".to_string() }
                a { href: url.clone(), class: "min-w-0 flex-1 hover:text-primary",
                    onclick: move |event: MouseEvent| { event.prevent_default(); PageNavigation::click(url.clone(), &event); },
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
    let url = vmux_session::Route::manager_for_project(&project, &status);
    rsx! {
        a { href: url.clone(), class: "flex items-center gap-1.5 rounded-md py-1 text-xs text-muted-foreground transition-colors hover:text-primary hover:underline",
            onclick: move |event: MouseEvent| { event.prevent_default(); event.stop_propagation(); PageNavigation::click(url.clone(), &event); },
            span { class: "tabular-nums text-foreground/80", "{count}" }
            span { "{label}" }
            LineIconView { icon: LineIcon::ChevronDown, class: "size-3 -rotate-90 shrink-0 opacity-60" }
        }
    }
}

#[component]
fn ProjectActions(entry: ProjectEntry) -> Element {
    let mut open = use_signal(|| false);
    let mut confirm_open = use_signal(|| false);
    let mut editing = use_signal(|| false);
    let archived = entry.archived;
    let archive_label = if archived {
        translate("project-restore")
    } else {
        translate("common-archive")
    };
    let resume_url = entry.url.clone();
    let archive_url = entry.url.clone();
    let delete_url = entry.url.clone();
    let name = entry.name.clone();
    let confirm = use_memo(move || Some(confirm_open()));
    rsx! {
        Dropdown {
            open: open(),
            class: "shrink-0".to_string(),
            on_dismiss: move |_| open.set(false),
            Tooltip { label: translate("sessions-actions"),
                button {
                    r#type: "button",
                    class: if open() {
                        "flex size-7 items-center justify-center rounded-md bg-foreground/[0.08] text-foreground"
                    } else {
                        "flex size-7 items-center justify-center rounded-md text-muted-foreground opacity-0 transition-all hover:bg-foreground/[0.08] hover:text-foreground group-hover:opacity-100 focus-visible:opacity-100"
                    },
                    aria_label: translate("sessions-actions"),
                    onclick: move |event| {
                        event.stop_propagation();
                        open.set(!open());
                    },
                    LineIconView { icon: LineIcon::Ellipsis, class: "size-3.5".to_string() }
                }
            }
            if open() {
                DropdownPopup {
                    align: DropdownAlign::End,
                    class: "w-40 p-1",
                    onclick: move |event: MouseEvent| event.stop_propagation(),
                    ProjectActionMenuItem {
                        icon: LineIcon::MessagesRound,
                        label: translate("sessions-resume"),
                        danger: false,
                        onclick: move |_| {
                            open.set(false);
                            PageNavigation::gesture(resume_url.clone(), NavigationGesture::default());
                        },
                    }
                    ProjectActionMenuItem {
                        icon: LineIcon::Pencil,
                        label: translate("project-edit"),
                        danger: false,
                        onclick: move |_| { open.set(false); editing.set(true); },
                    }
                    ProjectActionMenuItem {
                        icon: if archived { LineIcon::RotateCcw } else { LineIcon::Archive },
                        label: archive_label.clone(),
                        danger: false,
                        onclick: move |_| {
                            open.set(false);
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
                            open.set(false);
                            confirm_open.set(true);
                        },
                    }
                }
            }
        }
        if editing() { ProjectEditor { entry: Some(entry.clone()), onclose: move |_| editing.set(false) } }
        AlertDialogRoot {
            open: Into::<ReadSignal<Option<bool>>>::into(confirm),
            on_open_change: Callback::new(move |next| confirm_open.set(next)),
            default_open: false,
            attributes: vec![],
            AlertDialogContent { attributes: vec![],
                AlertDialogTitle { attributes: vec![], {translate("common-delete")} }
                AlertDialogDescription { attributes: vec![],
                    {translate_with(
                        "editor-delete-confirm",
                        &[("name", TranslationValue::String(&name))],
                    )}
                }
                AlertDialogActions { attributes: vec![],
                    AlertDialogCancel {
                        attributes: vec![],
                        on_click: Some(EventHandler::new(move |event: MouseEvent| {
                            event.stop_propagation();
                            confirm_open.set(false);
                        })),
                        {translate("common-cancel")}
                    }
                    AlertDialogAction {
                        attributes: vec![],
                        on_click: Some(EventHandler::new(move |event: MouseEvent| {
                            event.stop_propagation();
                            confirm_open.set(false);
                            let _ = send(&ProjectDeleteRequest { url: delete_url.clone() });
                        })),
                        {translate("common-delete")}
                    }
                }
            }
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
        "flex h-8 w-full items-center gap-2 rounded-md px-2 text-left text-[11px] text-ansi-1 hover:bg-ansi-1/10"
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
    let mut open = use_signal(|| false);
    rsx! {
        if let Some(mut controls) = toolbar {
            {
                controls.push(ToolbarControl::button(translate("common-add"), move |_| open.set(true)).icon(LineIcon::Plus).disabled(pending));
                rsx! { PageToolbar { controls } }
            }
        } else if compact {
            ManagerAddButton { label: translate("common-add"), disabled: pending, active: open(), onclick: move |_| open.set(true) }
        } else {
            Button { variant: ButtonVariant::Primary, size: ButtonSize::Sm, disabled: pending, onclick: move |_| open.set(true),
                LineIconView { icon: LineIcon::Plus, class: "size-3.5" }
                {translate("common-add")}
            }
        }
        if open() { ProjectEditor { entry: None, onclose: move |_| open.set(false) } }
    }
}

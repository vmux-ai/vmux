use dioxus::prelude::*;
use vmux_api::{ProjectBranch, ProjectRow};

use crate::cn::cn;
use crate::components::avatar::IdentityOrb;
use crate::components::dropdown::{
    DropdownOpenMode, DropdownOption, DropdownPlacement, DropdownPopup, DropdownTrigger,
};
use crate::components::prompt_box::{
    PROMPT_MENU_INDENT, PROMPT_MENU_ROW, PromptMenuRow, PromptPopup, PromptPopupPlacement,
};
use crate::components::skeleton::Skeleton;
use crate::i18n::translate;
use crate::icon::{BuiltinIconView, LineIcon, LineIconView};

#[component]
pub fn ProjectSelectTrigger(
    label: String,
    title: String,
    open: bool,
    #[props(default)] seed: String,
    #[props(default)] class: String,
    #[props(default)] open_mode: DropdownOpenMode,
    #[props(default)] on_hover_open: Option<EventHandler<()>>,
    onclick: EventHandler<()>,
) -> Element {
    let leading = if seed.is_empty() {
        rsx! { BuiltinIconView {
            icon: vmux_api::BuiltinIcon::Project,
            class: "size-4 shrink-0 text-muted-foreground".to_string(),
        } }
    } else {
        rsx! { IdentityOrb {
            seed,
            alt: label.clone(),
            class: "size-4".to_string(),
        } }
    };
    rsx! {
        DropdownTrigger {
            label,
            title,
            open,
            open_mode,
            on_hover_open,
            class: cn([class.as_str()]),
            leading,
            onclick,
        }
    }
}

#[component]
pub fn ProjectSelectPopup(
    projects: Vec<ProjectRow>,
    selected_path: String,
    #[props(default)] class: String,
    #[props(default)] match_width: bool,
    #[props(default)] placement: DropdownPlacement,
    #[props(default)] add_label: Option<String>,
    #[props(default)] empty_label: Option<String>,
    on_pick: EventHandler<ProjectRow>,
    on_add: EventHandler<()>,
    #[props(default)] on_open_selected: Option<EventHandler<ProjectRow>>,
    #[props(default)] on_rename_selected: Option<EventHandler<ProjectRow>>,
    #[props(default)] on_remove_selected: Option<EventHandler<ProjectRow>>,
    #[props(default)] on_open_all: Option<EventHandler<()>>,
) -> Element {
    let has_projects = !projects.is_empty();
    let selected_project = projects
        .iter()
        .find(|project| project.path == selected_path)
        .cloned();
    let add_label = add_label.unwrap_or_else(|| translate("common-add"));
    rsx! {
        DropdownPopup { match_width, placement, class: cn([class.as_str(), "p-1.5"]),
            if !has_projects {
                if let Some(empty) = empty_label {
                    div { class: "px-2 py-2 text-ui text-muted-foreground", "{empty}" }
                }
            }
            for project in projects {
                {
                    let selected = project.path == selected_path;
                    let row = project.clone();
                    rsx! {
                        DropdownOption {
                            key: "project-select-{project.path}",
                            label: project.label.clone(),
                            secondary: project.display_path.clone(),
                            selected,
                            disabled: project.missing,
                            title: "{project.display_path}",
                            onclick: move |_| on_pick.call(row.clone()),
                            leading: rsx! { IdentityOrb {
                                seed: project.identity_seed().to_string(),
                                alt: project.label.clone(),
                                class: "size-5".to_string(),
                            } },
                            trailing: rsx! { if selected {
                                LineIconView { icon: LineIcon::Check, class: "size-3.5 shrink-0" }
                            } },
                        }
                    }
                }
            }
            if has_projects {
                div { class: "mx-1 my-1 h-px bg-surface-hover" }
            }
            if let (Some(handler), Some(project)) = (on_rename_selected, selected_project.clone()) {
                DropdownOption {
                    label: translate("project-rename"),
                    selected: false,
                    onclick: move |_| handler.call(project.clone()),
                    leading: rsx! { LineIconView { icon: LineIcon::Pencil, class: "size-4 shrink-0" } },
                }
            }
            if let (Some(handler), Some(project)) = (on_open_selected, selected_project.clone()) {
                {
                    let row = project.clone();
                    rsx! {
                        DropdownOption {
                            label: translate("project-open"),
                            selected: false,
                            onclick: move |_| handler.call(row.clone()),
                            leading: rsx! { BuiltinIconView {
                                icon: vmux_api::BuiltinIcon::Project,
                                class: "size-4 shrink-0".to_string(),
                            } },
                        }
                    }
                }
            }
            if let Some(handler) = on_open_all {
                DropdownOption {
                    label: translate("project-all"),
                    selected: false,
                    onclick: move |_| handler.call(()),
                    leading: rsx! { LineIconView { icon: LineIcon::List, class: "size-4 shrink-0" } },
                }
            }
            DropdownOption {
                label: add_label,
                selected: false,
                onclick: move |_| on_add.call(()),
                leading: rsx! { LineIconView { icon: LineIcon::Plus, class: "size-4 shrink-0" } },
            }
            if let (Some(handler), Some(project)) = (on_remove_selected, selected_project) {
                div { class: "mx-1 my-1 h-px bg-surface-hover" }
                DropdownOption {
                    label: translate("project-remove"),
                    title: translate("project-remove-description"),
                    class: "text-destructive hover:text-destructive".to_string(),
                    selected: false,
                    onclick: move |_| handler.call(project.clone()),
                    leading: rsx! { LineIconView { icon: LineIcon::Trash, class: "size-4 shrink-0" } },
                }
            }
        }
    }
}

#[derive(Clone, PartialEq, Props)]
pub struct ProjectPickerProps {
    #[props(default)]
    pub placement: PromptPopupPlacement,
    pub projects: Vec<ProjectRow>,
    #[props(default)]
    pub loaded: bool,
    #[props(default)]
    pub cursor: usize,
    #[props(default)]
    pub on_hover: Option<EventHandler<usize>>,
    pub on_pick: EventHandler<ProjectPick>,
    pub on_choose_another: EventHandler<()>,
    pub on_dismiss: EventHandler<()>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectPick {
    pub project: String,
    pub branch: String,
    pub checkout: String,
}

#[component]
pub fn ProjectPicker(props: ProjectPickerProps) -> Element {
    let ProjectPickerProps {
        placement,
        projects,
        loaded,
        cursor,
        on_hover,
        on_pick,
        on_choose_another,
        on_dismiss,
    } = props;
    let mut roots = Vec::new();
    for project in &projects {
        if project.depth == 0 {
            roots.push(project.clone());
        }
    }
    let empty_class = cn([PROMPT_MENU_ROW, "text-muted-foreground"]);
    let choose_another_row = String::from(PromptMenuRow {
        at_cursor: cursor == roots.len(),
    });
    let choose_another_class = cn([
        choose_another_row.as_str(),
        "text-muted-foreground hover:text-foreground",
    ]);
    rsx! {
        PromptPopup {
            placement,
            heading: translate("composer-project"),
            on_dismiss: move |()| on_dismiss.call(()),
            if roots.is_empty() {
                if loaded {
                    div { class: empty_class, {translate("agent-project-none")} }
                } else {
                    PromptMenuSkeleton { rows: 3 }
                }
            }
            for (index , project) in roots.iter().enumerate() {
                ProjectPickerRow {
                    key: "pp{project.path}",
                    project: project.clone(),
                    at_cursor: index == cursor,
                    on_hover: move |()| {
                        if let Some(hover) = on_hover {
                            hover.call(index);
                        }
                    },
                    on_pick: move |pick| on_pick.call(pick),
                }
            }
            div { class: "mx-1.5 my-1 h-px bg-border/60" }
            button {
                class: choose_another_class,
                onmousedown: move |event| event.prevent_default(),
                onmouseenter: move |_| {
                    if let Some(hover) = on_hover {
                        hover.call(roots.len());
                    }
                },
                onclick: move |_| on_choose_another.call(()),
                {translate("agent-project-choose-another")}
            }
        }
    }
}

#[component]
pub fn GitRefPicker(
    #[props(default)] placement: PromptPopupPlacement,
    project: String,
    branches: Vec<ProjectBranch>,
    loaded: bool,
    #[props(default)] cursor: usize,
    #[props(default)] on_hover: Option<EventHandler<usize>>,
    on_pick: EventHandler<ProjectPick>,
    on_dismiss: EventHandler<()>,
) -> Element {
    let empty_class = cn([PROMPT_MENU_ROW, "text-muted-foreground"]);
    rsx! {
        PromptPopup {
            placement,
            heading: translate("composer-branch"),
            on_dismiss: move |()| on_dismiss.call(()),
            if !loaded {
                PromptMenuSkeleton { rows: 4 }
            } else if branches.is_empty() {
                div { class: empty_class, {translate("agent-project-no-branches")} }
            } else {
                for (index , branch) in branches.into_iter().enumerate() {
                    ProjectBranchRow {
                        key: "bp{branch.branch}",
                        project: project.clone(),
                        branch,
                        indent: false,
                        at_cursor: index == cursor,
                        on_hover: move |()| {
                            if let Some(hover) = on_hover {
                                hover.call(index);
                            }
                        },
                        on_pick: move |pick| on_pick.call(pick),
                    }
                }
            }
        }
    }
}

#[component]
fn PromptMenuSkeleton(rows: usize) -> Element {
    const WIDTHS: [&str; 4] = ["w-[88%]", "w-[76%]", "w-[64%]", "w-[52%]"];

    rsx! {
        div { class: "flex flex-col gap-1 px-3 py-2",
            for (row, width) in WIDTHS.iter().take(rows).enumerate() {
                Skeleton {
                    key: "skeleton-{row}",
                    class: cn(["h-5 bg-surface-hover", width]),
                }
            }
        }
    }
}

#[component]
fn ProjectPickerRow(
    project: ProjectRow,
    at_cursor: bool,
    on_hover: EventHandler<()>,
    on_pick: EventHandler<ProjectPick>,
) -> Element {
    let path = project.path.clone();
    rsx! {
        button {
            class: String::from(PromptMenuRow { at_cursor }),
            onmousedown: move |event| event.prevent_default(),
            onmouseenter: move |_| on_hover.call(()),
            onclick: move |_| on_pick.call(ProjectPick {
                project: path.clone(),
                branch: String::new(),
                checkout: String::new(),
            }),
            IdentityOrb {
                seed: project.identity_seed().to_string(),
                alt: project.label.clone(),
                class: "size-4 shrink-0".to_string(),
            }
            span {
                class: if project.missing { "min-w-0 flex-1 truncate font-medium text-muted-foreground/60 line-through" } else { "min-w-0 flex-1 truncate font-medium text-foreground" },
                "{project.label}"
            }
            if !project.branch.is_empty() {
                span { class: "shrink-0 font-mono text-ui-xxs text-muted-foreground", "{project.branch}" }
            }
            if project.is_active {
                LineIconView { icon: LineIcon::Check, class: "h-3.5 w-3.5 shrink-0 text-success".to_string() }
            }
        }
    }
}

#[component]
fn ProjectBranchRow(
    project: String,
    branch: ProjectBranch,
    indent: bool,
    at_cursor: bool,
    on_hover: EventHandler<()>,
    on_pick: EventHandler<ProjectPick>,
) -> Element {
    let held = !branch.checkout.is_empty();
    let title = match held {
        true => translate("agent-project-open-worktree"),
        false => translate("agent-project-create-worktree"),
    };
    let pick = ProjectPick {
        project,
        branch: branch.branch.clone(),
        checkout: branch.checkout.clone(),
    };
    let row_class = String::from(PromptMenuRow { at_cursor });
    rsx! {
        button {
            class: cn([
                row_class.as_str(),
                if indent { PROMPT_MENU_INDENT } else { "" },
            ]),
            title: "{title}",
            onmousedown: move |event| event.prevent_default(),
            onmouseenter: move |_| on_hover.call(()),
            onclick: move |_| on_pick.call(pick.clone()),
            span { class: "truncate font-mono text-foreground", "{branch.branch}" }
            div { class: "ml-auto flex shrink-0 items-center gap-2",
                GitRefChangeStat {
                    insertions: branch.insertions,
                    deletions: branch.deletions,
                }
                if held {
                    span { class: "shrink-0 truncate rounded bg-surface-hover px-1.5 py-0.5 text-ui-xxs text-muted-foreground", "{branch.label}" }
                } else {
                    span { class: "shrink-0 text-ui-xxs text-muted-foreground/70", "+" }
                }
            }
        }
    }
}

#[component]
fn GitRefChangeStat(insertions: u32, deletions: u32) -> Element {
    if insertions == 0 && deletions == 0 {
        return rsx! {};
    }
    rsx! {
        span {
            class: "flex shrink-0 items-center gap-1 font-mono text-ui-xxs tabular-nums",
            title: translate("agent-project-branch-change"),
            if insertions > 0 {
                span { class: "text-emerald-600 dark:text-emerald-400", "+{insertions}" }
            }
            if deletions > 0 {
                span { class: "text-rose-600 dark:text-rose-400", "−{deletions}" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::dropdown::Dropdown;
    use crate::components::sheet::SheetSelectorRow;
    use dioxus::core::{AttributeValue, ElementId, Mutation, VirtualDom};
    use dioxus_html::{
        EventData, SerializedHtmlEventConverter, SerializedMouseData, set_event_converter,
    };
    use std::{
        cell::{Cell, RefCell},
        collections::HashMap,
        rc::Rc,
    };

    #[derive(Default)]
    struct MenuRequests {
        removed: RefCell<Vec<ProjectRow>>,
        collections: Cell<usize>,
        context: Cell<usize>,
    }

    #[component]
    fn Menu() -> Element {
        let requests = use_context::<Rc<MenuRequests>>();
        let removed = requests.clone();
        let collections = requests.clone();
        rsx! {
            Dropdown { open: true, on_dismiss: move |_| {},
                SheetSelectorRow {
                    label: "Projects".to_string(), open: true, onclick: move |_| {},
                    on_context_open: move |_| requests.context.set(requests.context.get() + 1),
                }
                ProjectSelectPopup {
                    projects: vec![
                        ProjectRow { path: "/first".to_string(), identity: "vmux://projects/first".to_string(), label: "First".to_string(), ..Default::default() },
                        ProjectRow { path: "/second".to_string(), identity: "vmux://projects/second".to_string(), label: "Second".to_string(), ..Default::default() },
                    ],
                    selected_path: "/second".to_string(),
                    on_pick: move |_| {}, on_add: move |_| {},
                    on_open_all: move |_| collections.collections.set(collections.collections.get() + 1),
                    on_remove_selected: move |project| removed.removed.borrow_mut().push(project),
                }
            }
        }
    }

    struct ProjectMenu {
        dom: VirtualDom,
        requests: Rc<MenuRequests>,
        options: HashMap<String, ElementId>,
        trigger: ElementId,
    }

    impl ProjectMenu {
        fn mount() -> Self {
            set_event_converter(Box::new(SerializedHtmlEventConverter));
            let requests = Rc::new(MenuRequests::default());
            let mut dom = VirtualDom::new(Menu);
            dom.provide_root_context(requests.clone());
            let mut options = HashMap::new();
            let mut trigger = None;
            for mutation in dom.rebuild_to_vec().edits {
                match mutation {
                    Mutation::SetAttribute {
                        name: "aria-label",
                        value: AttributeValue::Text(label),
                        id,
                        ..
                    } => {
                        options.insert(label.to_string(), id);
                    }
                    Mutation::NewEventListener { name, id } if name == "contextmenu" => {
                        trigger = Some(id)
                    }
                    _ => {}
                }
            }
            Self {
                dom,
                requests,
                options,
                trigger: trigger.unwrap(),
            }
        }

        fn event(&mut self, name: &str, target: ElementId) {
            self.dom.runtime().handle_event(
                name,
                Event::new(
                    EventData::Mouse(SerializedMouseData::default()).into_any(),
                    true,
                ),
                target,
            );
            self.dom.render_immediate_to_vec();
        }
    }

    #[test]
    fn project_menu_opens_on_context_click_and_removes_the_selected_project() {
        let mut menu = ProjectMenu::mount();
        menu.event("contextmenu", menu.trigger);
        assert_eq!(menu.requests.context.get(), 1);
        menu.event("click", menu.options[&translate("project-all")]);
        assert_eq!(menu.requests.collections.get(), 1);
        menu.event("click", menu.options[&translate("project-remove")]);
        let removed = menu.requests.removed.borrow();
        assert_eq!(removed.len(), 1);
        assert_eq!(removed[0].identity, "vmux://projects/second");
        assert_eq!(removed[0].path, "/second");
    }
}

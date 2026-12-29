use dioxus::prelude::*;

pub use collection::{
    ManagerBadge, ManagerButton, ManagerButtonVariant, ManagerCard, ManagerCollection,
    ManagerDetails, ManagerGridSize, ManagerItem, ManagerList, ManagerRow, ManagerSection,
    ManagerThumbnail, ManagerTone, ManagerView, ManagerViewToggle,
};
pub use search::{
    ManagerAddButton, ManagerExpandableSearch, ManagerFilterSearch, ManagerIconButton,
    ManagerSearch, ManagerSearchAction, ManagerSearchRow, ManagerSelect, ManagerSelectItem,
};
pub use states::{ManagerEmpty, ManagerSkeleton, ManagerSpinner};

use crate::cn::cn;
use crate::components::page::{PageHeader, PageShell, PageSidebarToggle, PageToolbarRow};
use crate::components::resize::{ColumnResizeHandle, ResizeDragOverlay};
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};

mod collection;
mod search;
mod states;

#[component]
pub fn ManagerPage(children: Element) -> Element {
    rsx! {
        PageShell { {children} }
    }
}

#[derive(Clone, Copy)]
struct SidebarState {
    open: Signal<bool>,
}

impl SidebarState {
    fn is_open() -> bool {
        try_consume_context::<Self>()
            .map(|state| (state.open)())
            .unwrap_or(true)
    }
}

const NARROW_SIDEBAR_THRESHOLD_PX: f64 = 560.0;

#[component]
pub fn WorkspaceLayout(
    #[props(default = rsx! {})] toolbar: Element,
    #[props(default = rsx! {})] sidebar: Element,
    #[props(default)] search: Option<Element>,
    #[props(default = true)] show_sidebar: bool,
    #[props(default)] resizable: bool,
    #[props(default = NARROW_SIDEBAR_THRESHOLD_PX)] narrow_threshold_px: f64,
    #[props(default = 240u32)] default_sidebar_width: u32,
    #[props(default = 160.0)] min_sidebar_width: f64,
    #[props(default = 42u32)] max_sidebar_vw: u32,
    #[props(default = 0.0)] squeeze_tolerance_px: f64,
    #[props(default)] initial_sidebar_open: Option<bool>,
    #[props(default)] sidebar_label: Option<String>,
    children: Element,
) -> Element {
    let mut sidebar_width = use_signal(move || default_sidebar_width);
    let mut sidebar_open = use_signal(move || {
        initial_sidebar_open.unwrap_or(!cfg!(any(target_os = "ios", target_os = "android")))
    });
    let mut user_toggled = use_signal(|| false);
    use_context_provider(move || SidebarState { open: sidebar_open });
    let mut resizing = use_signal(|| false);
    let mut resize_origin = use_signal(|| None::<(f64, u32)>);
    let duration = crate::motion::Motion::LAYOUT_MS;
    let search_opacity = if sidebar_open() { 1 } else { 0 };
    let toolbar_class = if search.is_some() {
        "min-h-11 gap-2 border-b border-border-subtle px-3"
    } else {
        "gap-2 border-b border-border-subtle px-3"
    };
    let width_expr = format!("min(var(--vmux-sidebar-width),{max_sidebar_vw}vw)");
    let sidebar_style = if sidebar_open() {
        format!(
            "width:{width_expr};opacity:1;border-right-width:1px;transition-duration:{duration}ms;"
        )
    } else if resizable {
        format!("width:0px;opacity:0;border-right-width:0px;transition-duration:{duration}ms;")
    } else {
        format!("width:40px;opacity:1;border-right-width:0px;transition-duration:{duration}ms;")
    };
    let inner_panel_style = if resizable {
        format!("width:{width_expr};transition-duration:{duration}ms;")
    } else {
        String::new()
    };
    let inner_panel_class = if !resizable {
        "flex min-h-0 w-full flex-1 flex-col overflow-y-auto px-1 pb-2"
    } else if sidebar_open() {
        "flex min-h-0 flex-1 flex-col overflow-y-auto px-1 pb-2 translate-x-0 opacity-100 transition-[translate,opacity] ease-out motion-reduce:transition-none"
    } else {
        "pointer-events-none flex min-h-0 flex-1 flex-col overflow-y-auto px-1 pb-2 -translate-x-3 opacity-0 transition-[translate,opacity] ease-out motion-reduce:transition-none"
    };
    rsx! {
        div {
            class: "relative flex min-h-0 flex-1 overflow-hidden",
            style: "--vmux-sidebar-width:{sidebar_width}px;",
            onresize: move |event: Event<ResizeData>| {
                if !user_toggled()
                    && let Ok(size) = event.get_border_box_size()
                    && size.width.is_finite()
                    && size.width > 0.0
                {
                    let open_now = *sidebar_open.peek();
                    let needed = if open_now {
                        (narrow_threshold_px - squeeze_tolerance_px).max(0.0)
                    } else {
                        narrow_threshold_px
                    };
                    let should_open = size.width >= needed;
                    if open_now != should_open {
                        sidebar_open.set(should_open);
                    }
                }
            },
            if show_sidebar {
                aside {
                    class: if resizing() {
                        "relative flex min-h-0 shrink-0 flex-col overflow-hidden border-r border-border-subtle bg-surface-subtle transition-none"
                    } else {
                        "relative flex min-h-0 shrink-0 flex-col overflow-hidden border-r border-border-subtle bg-surface-subtle transition-[width,opacity] ease-out motion-reduce:transition-none"
                    },
                    style: sidebar_style,
                    aria_hidden: resizable && !sidebar_open(),
                    inert: (resizable && !sidebar_open()).then_some(""),
                    if let Some(search) = &search {
                        div {
                            class: "shrink-0 transition-opacity motion-reduce:transition-none",
                            style: "width:{width_expr};opacity:{search_opacity};transition-duration:{duration}ms;",
                            aria_hidden: !sidebar_open(),
                            inert: (!sidebar_open()).then_some(""),
                            {search.clone()}
                        }
                    }
                    div {
                        class: inner_panel_class,
                        style: "{inner_panel_style}",
                        {sidebar}
                    }
                    if resizable && sidebar_open() {
                        ColumnResizeHandle {
                            active: resizing(),
                            on_start: move |x| {
                                resize_origin.set(Some((x, sidebar_width())));
                                resizing.set(true);
                            },
                        }
                    }
                }
            }
            div { class: "flex min-w-0 flex-1 flex-col overflow-hidden",
                PageToolbarRow {
                    class: toolbar_class.to_string(),
                    if show_sidebar {
                        PageSidebarToggle {
                            open: sidebar_open(),
                            label: sidebar_label.unwrap_or_else(|| translate("schema-side-sheet")),
                            ontoggle: move |_| {
                                user_toggled.set(true);
                                sidebar_open.set(!sidebar_open());
                            },
                        }
                    }
                    if !show_sidebar {
                        if let Some(search) = search {
                            div { class: "min-w-0 shrink-0", style: "width:{width_expr};", {search} }
                        }
                    }
                    div { class: "min-w-0 flex-1", {toolbar} }
                }
                {children}
            }
            if let Some((origin_x, origin_width)) = resize_origin().filter(|_| resizing()) {
                ResizeDragOverlay {
                    origin_x,
                    origin_width: f64::from(origin_width),
                    min_width: min_sidebar_width,
                    max_width: 600.0,
                    on_resize: move |width| sidebar_width.set(width as u32),
                    on_commit: move |width| {
                        sidebar_width.set(width as u32);
                        resize_origin.set(None);
                        resizing.set(false);
                    },
                    on_cancel: move |_| {
                        resize_origin.set(None);
                        resizing.set(false);
                    },
                }
            }
        }
    }
}

#[component]
pub fn ManagerSidebarSection(title: String, children: Element) -> Element {
    let open = SidebarState::is_open();
    let duration = crate::motion::Motion::LAYOUT_MS;
    let height = if open { 24 } else { 0 };
    let padding = if open { 4 } else { 0 };
    let opacity = if open { 1 } else { 0 };
    rsx! {
        section { class: "flex flex-col gap-0.5",
            h2 {
                class: "overflow-hidden whitespace-nowrap px-2 text-ui-xxs font-medium text-muted-foreground/65 transition-[max-height,opacity,padding] motion-reduce:transition-none",
                style: "max-height:{height}px;padding-bottom:{padding}px;opacity:{opacity};transition-duration:{duration}ms;",
                aria_hidden: !open,
                "{title}"
            }
            {children}
        }
    }
}

#[component]
pub fn ManagerSidebarItem(
    label: String,
    count: usize,
    selected: bool,
    #[props(default = true)] show_count: bool,
    #[props(default = "text-ui-xs".to_string())] text_class: String,
    #[props(default)] icon: Option<LineIcon>,
    #[props(default)] builtin_icon: Option<vmux_api::BuiltinIcon>,
    #[props(default)] leading: Option<Element>,
    #[props(default)] dot: String,
    onclick: EventHandler<MouseEvent>,
) -> Element {
    let open = SidebarState::is_open();
    let duration = crate::motion::Motion::LAYOUT_MS;
    let gap = if open { 8 } else { 0 };
    let opacity = if open { 1 } else { 0 };
    let count_width = if open { "4rem" } else { "0px" };
    let class = if selected {
        "bg-surface-hover text-foreground"
    } else {
        "text-muted-foreground hover:bg-surface-subtle hover:text-foreground"
    };
    rsx! {
        button {
            r#type: "button",
            class: "flex h-8 w-full items-center rounded-md px-2 text-left {text_class} transition-[color,background-color,column-gap] motion-reduce:transition-none {class}",
            style: "column-gap:{gap}px;transition-duration:{duration}ms;",
            title: label.clone(),
            aria_label: label.clone(),
            aria_pressed: selected,
            onclick: move |event| onclick.call(event),
            span { class: "flex size-4 shrink-0 items-center justify-center",
                if let Some(leading) = leading {
                    {leading}
                } else if let Some(icon) = builtin_icon {
                    crate::icon::BuiltinIconView { icon, class: "size-3.5 shrink-0".to_string() }
                } else if let Some(icon) = icon {
                    LineIconView { icon, class: "size-3.5 shrink-0".to_string() }
                } else {
                    span { class: "size-2 shrink-0 rounded-full {dot}" }
                }
            }
            span {
                class: "min-w-0 flex-1 truncate transition-opacity motion-reduce:transition-none",
                style: "opacity:{opacity};transition-duration:{duration}ms;",
                aria_hidden: !open,
                "{label}"
            }
            if show_count {
                span {
                    class: "overflow-hidden text-ui-xxs tabular-nums text-muted-foreground/65 transition-[max-width,opacity] motion-reduce:transition-none",
                    style: "max-width:{count_width};opacity:{opacity};transition-duration:{duration}ms;",
                    aria_hidden: !open,
                    "{count}"
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManagerTab {
    pub id: String,
    pub label: String,
    pub href: String,
}

#[component]
pub fn ManagerTabs(
    active: String,
    tabs: Vec<ManagerTab>,
    #[props(default)] content_class: String,
    onselect: EventHandler<String>,
) -> Element {
    let content_class = if content_class.is_empty() {
        "mx-auto flex w-full items-center justify-center".to_string()
    } else {
        content_class
    };
    rsx! {
        nav { class: "flex shrink-0 overflow-x-auto bg-surface-subtle px-3 py-2 sm:px-5 sm:py-2.5",
            div { class: "{content_class}",
                div { class: "flex min-w-max items-center gap-0.5 rounded-lg bg-surface-hover p-1",
                    for tab in tabs {
                        a {
                            href: "{tab.href}",
                            onclick: move |event| {
                                event.prevent_default();
                                onselect.call(tab.href.clone());
                            },
                            aria_current: if tab.id == active { "page" } else { "false" },
                            class: if tab.id == active {
                                "flex h-7 items-center rounded-md bg-surface-hover px-3 text-xs font-semibold text-foreground"
                            } else {
                                "flex h-7 items-center rounded-lg px-3 text-xs font-medium text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground"
                            },
                            "{tab.label}"
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn ManagerHeader(
    title: String,
    count: usize,
    search_value: String,
    search_placeholder: String,
    onsearch: EventHandler<FormEvent>,
    onkeydown: Option<EventHandler<KeyboardEvent>>,
    #[props(default)] content_class: String,
    actions: Element,
) -> Element {
    let content_class = if content_class.is_empty() {
        "mx-auto w-full max-w-5xl".to_string()
    } else {
        content_class
    };
    rsx! {
        PageHeader { content_class,
            div {
                div { class: "flex items-center gap-3",
                    h1 { class: "text-base font-semibold tracking-tight", "{title}" }
                    span { class: "text-xs tabular-nums text-muted-foreground/70", "{count}" }
                    div { class: "flex-1" }
                    {actions}
                }
                input {
                    r#type: "search",
                    class: "mt-3 w-full rounded-lg bg-surface-subtle px-4 py-2.5 text-sm text-foreground outline-none transition-colors placeholder:text-muted-foreground/60 focus:bg-surface-hover focus-visible:ring-2 focus-visible:ring-ring/45",
                    placeholder: "{search_placeholder}",
                    value: "{search_value}",
                    oninput: move |event| onsearch.call(event),
                    onkeydown: move |event| {
                        if let Some(handler) = &onkeydown {
                            handler.call(event);
                        }
                    },
                }
            }
        }
    }
}

#[component]
pub fn ManagerToolbar(children: Element, #[props(default)] content_class: String) -> Element {
    let content_class = if content_class.is_empty() {
        "mx-auto flex h-full w-full max-w-5xl items-center gap-2.5".to_string()
    } else {
        content_class
    };
    rsx! {
        header { class: "h-11 shrink-0 bg-surface-subtle px-3 sm:px-5",
            div { class: "{content_class}", {children} }
        }
    }
}

#[component]
pub fn ManagerControls(children: Element, #[props(default)] class: String) -> Element {
    let class = if class.is_empty() {
        "flex min-h-7 items-center justify-end gap-2".to_string()
    } else {
        class
    };
    rsx! {
        div { class: "{class}", {children} }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum ManagerDetailFieldLayout {
    #[default]
    Stacked,
    Definition,
    Inline,
}

#[component]
pub fn ManagerDetailField(
    label: String,
    #[props(default)] layout: ManagerDetailFieldLayout,
    #[props(default)] class: String,
    #[props(default)] label_class: String,
    #[props(default)] value_class: String,
    children: Element,
) -> Element {
    match layout {
        ManagerDetailFieldLayout::Definition => {
            let dt_class = cn([
                "mb-1.5 text-ui-xxs text-muted-foreground/60",
                label_class.as_str(),
            ]);
            let dd_class = cn(["text-xs text-foreground-secondary", value_class.as_str()]);
            rsx! {
                div { class,
                    dt { class: dt_class, "{label}" }
                    dd { class: dd_class, {children} }
                }
            }
        }
        ManagerDetailFieldLayout::Inline => {
            let row_class = cn([
                "grid grid-cols-1 gap-1 sm:grid-cols-[5.5rem_minmax(0,1fr)] sm:items-center sm:gap-3",
                class.as_str(),
            ]);
            let dt_class = cn([
                "text-ui-xxs font-medium text-muted-foreground/70",
                label_class.as_str(),
            ]);
            rsx! {
                div { class: row_class,
                    span { class: dt_class, "{label}" }
                    {children}
                }
            }
        }
        ManagerDetailFieldLayout::Stacked => {
            let row_class = cn(["flex flex-col gap-2", class.as_str()]);
            let dt_class = cn(["font-medium text-muted-foreground", label_class.as_str()]);
            rsx! {
                div { class: row_class,
                    div { class: dt_class, "{label}" }
                    {children}
                }
            }
        }
    }
}

#[cfg(all(test, not(any(target_os = "ios", target_os = "android"))))]
mod tests {
    use super::*;
    use dioxus::core::{AttributeValue, ElementId, Mutation, VirtualDom};
    use dioxus::html::{
        EventData, SerializedHtmlEventConverter, SerializedMouseData, set_event_converter,
    };

    #[component]
    fn SidebarSearch() -> Element {
        rsx! {
            WorkspaceLayout {
                search: rsx! { input { r#type: "search", id: "sidebar-search" } },
                sidebar: rsx! { div { "Navigation" } },
                div { "Content" }
            }
        }
    }

    #[component]
    fn SidebarNavigation() -> Element {
        let mut selected = use_signal(|| false);
        rsx! {
            WorkspaceLayout {
                sidebar: rsx! { ManagerSidebarItem {
                    label: "Category".to_string(),
                    icon: Some(LineIcon::Search),
                    count: 0,
                    selected: selected(),
                    onclick: move |_| selected.set(true),
                } },
                div { "{selected}" }
            }
        }
    }

    #[derive(Default)]
    struct SidebarInert {
        blocked: bool,
        toggle: Option<ElementId>,
        item: Option<ElementId>,
    }

    impl SidebarInert {
        fn apply(&mut self, edits: Vec<Mutation>) {
            for edit in edits {
                match edit {
                    Mutation::SetAttribute {
                        name: "inert",
                        value,
                        ..
                    } => {
                        self.blocked = !matches!(value, AttributeValue::None);
                    }
                    Mutation::SetAttribute {
                        name: "title",
                        id,
                        value: AttributeValue::Text(value),
                        ..
                    } if value == "Category" => {
                        self.item = Some(id);
                    }
                    Mutation::SetAttribute {
                        name: "aria-expanded",
                        id,
                        ..
                    } => {
                        self.toggle = Some(id);
                    }
                    _ => {}
                }
            }
        }

        fn click(&mut self, dom: &mut VirtualDom) {
            let event = EventData::Mouse(SerializedMouseData::default());
            dom.runtime().handle_event(
                "click",
                Event::new(event.into_any(), true),
                self.toggle.unwrap(),
            );
            self.apply(dom.render_immediate_to_vec().edits);
        }
    }

    #[test]
    fn sidebar_search_is_interactive_while_open_and_inert_only_while_closed() {
        set_event_converter(Box::new(SerializedHtmlEventConverter));
        let mut dom = VirtualDom::new(SidebarSearch);
        let mut sidebar = SidebarInert::default();
        sidebar.apply(dom.rebuild_to_vec().edits);
        assert!(!sidebar.blocked);
        sidebar.click(&mut dom);
        assert!(sidebar.blocked);
        sidebar.click(&mut dom);
        assert!(!sidebar.blocked);
    }

    #[test]
    fn collapsed_sidebar_navigation_remains_interactive() {
        set_event_converter(Box::new(SerializedHtmlEventConverter));
        let mut dom = VirtualDom::new(SidebarNavigation);
        let mut sidebar = SidebarInert::default();
        sidebar.apply(dom.rebuild_to_vec().edits);
        let item = sidebar.item.unwrap();
        sidebar.click(&mut dom);
        assert!(!sidebar.blocked);
        let event = EventData::Mouse(SerializedMouseData::default());
        dom.runtime()
            .handle_event("click", Event::new(event.into_any(), true), item);
        let updates = dom.render_immediate_to_vec().edits;
        assert!(
            updates.iter().any(
                |update| matches!(update, Mutation::SetText { value, .. } if *value == "true")
            )
        );
    }
}

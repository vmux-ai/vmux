use crate::{
    GalleryCheckedRequest, GalleryChoiceRequest, GalleryClickRequest, GalleryDialogRequest,
    GalleryMenuRequest, GalleryTextRequest, GalleryUiState, Story,
};
use dioxus::prelude::component;
use dioxus::prelude::*;
use vmux_api::address::PageAddressUiState;
use vmux_ui::components::address::{AddressControls, AddressTrail};
use vmux_ui::components::alert_dialog::*;
use vmux_ui::components::badge::Badge;
use vmux_ui::components::breadcrumb::{
    BreadcrumbDropdown, BreadcrumbItem, BreadcrumbOption, BreadcrumbOptionIcon, BreadcrumbSelector,
    BreadcrumbSeparator, Breadcrumbs,
};
use vmux_ui::components::button::{Button, ButtonVariant};
use vmux_ui::components::code::ShellCode;
use vmux_ui::components::context_menu::{
    ContextMenu, ContextMenuContent, ContextMenuItem, ContextMenuTrigger,
};
use vmux_ui::components::copy::CopyButton;
use vmux_ui::components::dropdown::{
    Dropdown, DropdownOption, DropdownPopup, DropdownSelector, DropdownToggleIndicator,
    DropdownTrigger,
};
use vmux_ui::components::error_state::ErrorState;
use vmux_ui::components::filter::{FilterMenu, FilterOption, FilterPill, FilterTrigger};
use vmux_ui::components::icon::Icon;
use vmux_ui::components::kbd::{Kbd, KeySequence};
use vmux_ui::components::live_view_menu::LiveViewMenu;
use vmux_ui::components::manager::*;
use vmux_ui::components::motion::{Collapse, Collapsible, ContentTransition};
use vmux_ui::components::notice::{Notice, NoticeKind};
use vmux_ui::components::page::{PageContent, PageHeader, PageSidebarToggle, PageToolbarRow};
use vmux_ui::components::page_address::{AddressSurface, PageToolbar, ToolbarControl};
use vmux_ui::components::popup::Surface;
use vmux_ui::components::resize::ColumnResizeHandle;
use vmux_ui::components::segmented_control::{SegmentedControl, SegmentedControlItem};
use vmux_ui::components::sheet::{
    SheetHeaderAction, SheetHeaderChevron, SheetSelectorRow, SheetToggleRow,
};
use vmux_ui::components::start_hero::{StartBackdrop, StartHero};
use vmux_ui::components::tooltip::Tooltip;
use vmux_ui::components::tree_row::{
    FileTree, FileTreeChildren, FileTreeHeader, FileTreeRow, FileTreeRowGroup, FileTreeScroller,
    FileTreeSkeleton,
};
use vmux_ui::hooks::{send, use_ui_state};
use vmux_ui::i18n::translate;
use vmux_ui::icon::{
    BuiltinIconView, GitIconView, GitSymbol, GitSymbolView, LineIcon, LineIconView, PageIconView,
};

#[component]
pub(crate) fn ManagementPreview(state: GalleryUiState) -> Element {
    let revision = state.revision;
    let view = if state.checked {
        ManagerView::Grid
    } else {
        ManagerView::List
    };
    rsx! {
        fieldset { disabled: state.disabled, class: "space-y-6",
            ManagerTabs {
                active: state.choice.clone(),
                tabs: vec![
                    ManagerTab { id: "one".into(), label: translate("gallery-option-one"), href: "one".into() },
                    ManagerTab { id: "two".into(), label: translate("gallery-option-two"), href: "two".into() },
                ],
                onselect: move |choice| { let _ = send(&GalleryChoiceRequest { revision, choice }); },
            }
            ManagerHeader { title: "ManagerHeader", count: 2, search_value: state.text.clone(), search_placeholder: translate("gallery-search"),
                onsearch: move |event: FormEvent| { let _ = send(&GalleryTextRequest { revision, text: event.value() }); },
                actions: rsx! {
                    ManagerAddButton { label: "ManagerAddButton", disabled: state.disabled,
                        onclick: move |_| { let _ = send(&GalleryClickRequest { revision, label: "ManagerAddButton".into() }); },
                    }
                    ManagerIconButton { label: "ManagerIconButton", disabled: state.disabled,
                        onclick: move |_| { let _ = send(&GalleryClickRequest { revision, label: "ManagerIconButton".into() }); },
                        LineIconView { icon: LineIcon::Plus, class: "size-4" }
                    }
                },
            }
            div { class: "flex h-96 flex-col overflow-hidden rounded-lg bg-foreground/[0.025]",
                WorkspaceLayout {
                    resizable: true,
                    sidebar: rsx! {
                        ManagerSidebarSection { title: "ManagerSidebarSection",
                            for (choice, label) in [("one", "vmux"), ("two", "library")] {
                                ManagerSidebarItem { label, count: 1, selected: state.choice == choice, icon: LineIcon::Plus,
                                    onclick: move |_| { let _ = send(&GalleryChoiceRequest { revision, choice: choice.into() }); },
                                }
                            }
                        }
                    },
                    search: rsx! { ManagerSearchRow {
                        ManagerSearch { value: state.text.clone(), placeholder: translate("gallery-search"),
                            onsearch: move |text| { let _ = send(&GalleryTextRequest { revision, text }); },
                        }
                    } },
                    toolbar: rsx! {
                        ManagerToolbar {
                            ManagerControls {
                                ManagerViewToggle { view, list_label: translate("tools-view-list"), grid_label: translate("tools-view-grid"),
                                    onchange: move |view| { let _ = send(&GalleryCheckedRequest { revision, checked: view == ManagerView::Grid }); },
                                }
                                ManagerSearchAction { value: state.text.clone(), placeholder: translate("gallery-search"),
                                    onsearch: move |text| { let _ = send(&GalleryTextRequest { revision, text }); },
                                }
                            }
                        }
                    },
                    ManagerList {
                        ManagerSection { label: "ManagerSection", count: 2,
                            ManagerCollection { view,
                                for (index, row) in state.examples.projects.iter().enumerate() {
                                    {
                                        let choice = if index == 0 { "one" } else { "two" };
                                        rsx! {
                                            if view == ManagerView::Grid {
                                                ManagerCard { title: row.label.clone(), subtitle: row.display_path.clone(), selected: state.choice == choice,
                                                    icon: rsx! { ManagerThumbnail { fallback: row.label.clone() } },
                                                    meta: rsx! { ManagerBadge { "ManagerBadge" } },
                                                    actions: rsx! { ManagerButton { variant: ManagerButtonVariant::Secondary,
                                                        onclick: move |_| { let _ = send(&GalleryClickRequest { revision, label: "ManagerCard.action".into() }); },
                                                        {translate("gallery-sample")}
                                                    } },
                                                    onselect: move |_| { let _ = send(&GalleryChoiceRequest { revision, choice: choice.into() }); },
                                                }
                                            } else {
                                                ManagerRow { title: row.label.clone(), subtitle: row.display_path.clone(), selected: state.choice == choice,
                                                    icon: rsx! { ManagerThumbnail { fallback: row.label.clone() } },
                                                    meta: rsx! { ManagerBadge { "ManagerBadge" } },
                                                    actions: rsx! { ManagerButton { variant: ManagerButtonVariant::Secondary,
                                                        onclick: move |_| { let _ = send(&GalleryClickRequest { revision, label: "ManagerRow.action".into() }); },
                                                        {translate("gallery-sample")}
                                                    } },
                                                    onselect: move |_| { let _ = send(&GalleryChoiceRequest { revision, choice: choice.into() }); },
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
            div { class: "flex flex-wrap gap-3",
                for tone in [ManagerTone::Neutral, ManagerTone::Primary, ManagerTone::Green, ManagerTone::Amber] {
                    ManagerBadge { tone, "ManagerBadge" }
                }
                for variant in [ManagerButtonVariant::Primary, ManagerButtonVariant::Secondary, ManagerButtonVariant::Danger, ManagerButtonVariant::Ghost] {
                    ManagerButton { variant, disabled: state.disabled,
                        onclick: move |_| { let _ = send(&GalleryClickRequest { revision, label: "ManagerButton".into() }); },
                        "ManagerButton"
                    }
                }
            }
            ManagerSelect {
                value: Some(state.choice.clone()), placeholder: "ManagerSelect",
                items: vec![
                    ManagerSelectItem { value: "one".into(), label: translate("gallery-option-one") },
                    ManagerSelectItem { value: "two".into(), label: translate("gallery-option-two") },
                ],
                onselect: move |choice| { let _ = send(&GalleryChoiceRequest { revision, choice }); },
            }
            ManagerExpandableSearch { open: state.menu == "manager-search", active: !state.text.is_empty(), label: "ManagerExpandableSearch",
                ontoggle: {
                    let is_open = state.menu == "manager-search";
                    move |_| {
                        let menu = if is_open {
                            String::new()
                        } else {
                            "manager-search".into()
                        };
                        let _ = send(&GalleryMenuRequest { revision, menu });
                    }
                },
                ondismiss: move |_| { let _ = send(&GalleryMenuRequest { revision, menu: String::new() }); },
                ManagerSearch { value: state.text.clone(), placeholder: translate("gallery-search"),
                    onsearch: move |text| { let _ = send(&GalleryTextRequest { revision, text }); },
                }
            }
            Button { variant: ButtonVariant::Secondary,
                onclick: move |_| { let _ = send(&GalleryDialogRequest { revision, open: true }); },
                "ManagerDetails"
            }
            if state.dialog_open {
                ManagerDetails { title: "ManagerDetails", subtitle: translate("gallery-sample"),
                    icon: rsx! { ManagerThumbnail { fallback: "vmux" } },
                    actions: rsx! {},
                    onclose: move |_| { let _ = send(&GalleryDialogRequest { revision, open: false }); },
                    {translate("gallery-description")}
                }
            }
            ManagerSpinner { detail: "ManagerSpinner" }
            ManagerEmpty { title: "ManagerEmpty", detail: translate("gallery-sample") }
            ManagerSkeleton {}
        }
    }
}

#[component]
pub(crate) fn NavigationPreview(state: GalleryUiState) -> Element {
    let revision = state.revision;
    let dropdown_open = state.menu == "dropdown";
    let address = use_ui_state::<PageAddressUiState>().state;
    let address = address().address.unwrap_or_else(|| state.address.clone());
    rsx! {
        fieldset { disabled: state.disabled, class: "mx-auto w-full max-w-3xl space-y-6",
            match state.story {
                Story::Address | Story::PageAddress => rsx! {
                    AddressSurface { url: address.url.clone(),
                        onactivate: move |_| { let _ = send(&GalleryClickRequest { revision, label: "AddressSurface".into() }); },
                        AddressTrail { state: address.clone() }
                        AddressControls { state: address }
                    }
                    PageToolbar { controls: vec![
                        ToolbarControl::badge("ToolbarControl"),
                        ToolbarControl::button("Button", move |_| { let _ = send(&GalleryClickRequest { revision, label: "PageToolbar.button".into() }); }),
                        ToolbarControl::search(state.text.clone(), translate("gallery-search"), move |text| { let _ = send(&GalleryTextRequest { revision, text }); }),
                    ] }
                },
                Story::Breadcrumbs => rsx! {
                    Breadcrumbs {
                        BreadcrumbItem { label: "vmux", onclick: move |_| { let _ = send(&GalleryClickRequest { revision, label: "BreadcrumbItem".into() }); } }
                        BreadcrumbSeparator {}
                        BreadcrumbDropdown { label: "BreadcrumbDropdown", open: state.menu == "breadcrumb",
                            on_open_change: move |open| { let _ = send(&GalleryMenuRequest { revision, menu: if open { "breadcrumb".into() } else { String::new() } }); },
                            DropdownOption { label: translate("gallery-option-one"), selected: state.choice == "one",
                                onclick: move |_| { let _ = send(&GalleryChoiceRequest { revision, choice: "one".into() }); },
                            }
                        }
                        BreadcrumbSeparator {}
                        BreadcrumbSelector {
                            label: state.choice.clone(), value: state.choice.clone(),
                            options: vec![
                                BreadcrumbOption { label: translate("gallery-option-one"), value: "one".into(), identity_seed: "vmux".into(), icon_url: String::new(), icon: Some(vmux_api::BuiltinIcon::Layers) },
                                BreadcrumbOption { label: translate("gallery-option-two"), value: "two".into(), identity_seed: "library".into(), icon_url: String::new(), icon: None },
                            ],
                            onselect: move |choice| { let _ = send(&GalleryChoiceRequest { revision, choice }); },
                        }
                    }
                    BreadcrumbOptionIcon { class: "size-6", option: BreadcrumbOption { label: "vmux".into(), value: "one".into(), identity_seed: "vmux".into(), icon_url: String::new(), icon: Some(vmux_api::BuiltinIcon::Layers) } }
                },
                Story::Dropdown => rsx! {
                    div { class: "grid items-start gap-6 @lg/gallery:grid-cols-2",
                    div { class: "relative min-w-0 space-y-3",
                        p { class: "font-mono text-[11px] text-muted-foreground", "DropdownTrigger / DropdownPopup" }
                        Dropdown { open: state.menu == "dropdown", on_dismiss: move |_| { let _ = send(&GalleryMenuRequest { revision, menu: String::new() }); },
                            DropdownTrigger { label: state.choice.clone(), class: "inline-flex min-w-36 justify-between rounded-md bg-foreground/5 px-3 py-2", open: dropdown_open, disabled: state.disabled,
                                onclick: move |_| { let _ = send(&GalleryMenuRequest { revision, menu: if dropdown_open { String::new() } else { "dropdown".into() } }); },
                                trailing: rsx! { DropdownToggleIndicator { open: state.menu == "dropdown" } },
                            }
                            if state.menu == "dropdown" {
                                DropdownPopup {
                                    for choice in ["one", "two", "three"] {
                                        DropdownOption { label: translate(&format!("gallery-option-{choice}")), selected: state.choice == choice,
                                            onclick: move |_| { let _ = send(&GalleryChoiceRequest { revision, choice: choice.into() }); },
                                        }
                                    }
                                }
                            }
                        }
                    }
                    div { class: "relative min-w-0 space-y-3",
                        p { class: "font-mono text-[11px] text-muted-foreground", "DropdownSelector" }
                        DropdownSelector { label: state.choice.clone(), trigger_class: "inline-flex min-w-36 justify-between rounded-md bg-foreground/5 px-3 py-2", open: state.menu == "dropdown-selector", disabled: state.disabled,
                            on_open_change: move |open| { let _ = send(&GalleryMenuRequest { revision, menu: if open { "dropdown-selector".into() } else { String::new() } }); },
                            on_dismiss: move |_| { let _ = send(&GalleryMenuRequest { revision, menu: String::new() }); },
                            DropdownOption { label: translate("gallery-option-one"), selected: state.choice == "one",
                                onclick: move |_| { let _ = send(&GalleryChoiceRequest { revision, choice: "one".into() }); },
                            }
                        }
                    }
                    }
                },
                Story::SegmentedControl => rsx! {
                    SegmentedControl { active: state.choice.clone(),
                        items: vec![
                            SegmentedControlItem::new("one", translate("gallery-option-one")),
                            SegmentedControlItem::new("two", translate("gallery-option-two")),
                            SegmentedControlItem::new("three", translate("gallery-option-three")),
                        ],
                        onselect: move |choice| { let _ = send(&GalleryChoiceRequest { revision, choice }); },
                    }
                },
                Story::Sheet => rsx! {
                    div { class: "flex gap-2",
                        SheetHeaderAction { label: "SheetHeaderAction", active: state.checked,
                            onclick: move |_| { let _ = send(&GalleryCheckedRequest { revision, checked: !state.checked }); }, "+"
                        }
                        SheetHeaderChevron { label: "SheetHeaderChevron", expanded: state.checked,
                            onclick: move |_| { let _ = send(&GalleryCheckedRequest { revision, checked: !state.checked }); },
                        }
                    }
                    SheetToggleRow { label: "SheetToggleRow", expanded: state.checked,
                        onclick: move |_| { let _ = send(&GalleryCheckedRequest { revision, checked: !state.checked }); },
                    }
                    SheetSelectorRow { label: "SheetSelectorRow", open: state.checked,
                        onclick: move |_| { let _ = send(&GalleryCheckedRequest { revision, checked: !state.checked }); },
                    }
                },
                Story::FileTree => rsx! {
                    FileTree {
                        FileTreeHeader { "FileTreeHeader" }
                        FileTreeScroller { class: "h-56",
                            FileTreeRowGroup {
                                FileTreeRow { path: "/example/src", label: "src", is_dir: true, expanded: state.checked, show_dir_icon: true,
                                    on_activate: move |_| { let _ = send(&GalleryCheckedRequest { revision, checked: !state.checked }); },
                                }
                                FileTreeChildren { expanded: state.checked,
                                    for (choice, path) in [("one", "example.rs"), ("two", "main.rs")] {
                                        FileTreeRow { path, label: path, is_dir: false, depth: 1, active: state.choice == choice,
                                            on_activate: move |_| { let _ = send(&GalleryChoiceRequest { revision, choice: choice.into() }); },
                                        }
                                    }
                                }
                            }
                        }
                    }
                    FileTreeSkeleton { rows: 4 }
                },
                _ => rsx! {},
            }
        }
    }
}

#[component]
pub(crate) fn SurfacePreview(state: GalleryUiState) -> Element {
    let revision = state.revision;
    rsx! {
        fieldset { disabled: state.disabled, class: "mx-auto max-w-3xl space-y-6",
            match state.story {
                Story::AlertDialog => rsx! {
                    Button { onclick: move |_| { let _ = send(&GalleryDialogRequest { revision, open: true }); }, {translate("gallery-open-dialog")} }
                    AlertDialogRoot { open: Some(state.dialog_open),
                        on_open_change: move |open| { let _ = send(&GalleryDialogRequest { revision, open }); },
                        AlertDialogContent {
                            AlertDialogTitle { {translate("gallery-sample")} }
                            AlertDialogDescription { {translate("gallery-description")} }
                            AlertDialogActions {
                                AlertDialogCancel { on_click: move |_| { let _ = send(&GalleryDialogRequest { revision, open: false }); }, {translate("gallery-close")} }
                                AlertDialogAction { on_click: move |_| { let _ = send(&GalleryClickRequest { revision, label: "AlertDialogAction".into() }); }, {translate("gallery-sample")} }
                            }
                        }
                    }
                },
                Story::ContextMenu => rsx! {
                    ContextMenu { disabled: state.disabled, open: Some(state.dialog_open),
                        on_open_change: move |open| { let _ = send(&GalleryDialogRequest { revision, open }); },
                        ContextMenuTrigger { class: "flex h-40 items-center justify-center rounded-lg bg-foreground/5", "ContextMenuTrigger" }
                        ContextMenuContent {
                            for (index, choice) in ["one", "two", "three"].into_iter().enumerate() {
                                ContextMenuItem { index, value: choice.to_string(),
                                    on_select: move |_| { let _ = send(&GalleryChoiceRequest { revision, choice: choice.into() }); },
                                    {translate(&format!("gallery-option-{choice}"))}
                                }
                            }
                        }
                    }
                },
                Story::Badge => rsx! {
                    div { class: "flex flex-wrap items-center gap-3",
                        Badge { "Badge" }
                        Badge { class: "rounded-full bg-primary/10 px-2 py-1 text-primary", {translate("gallery-sample")} }
                        Badge { class: "rounded-full bg-success/10 px-2 py-1 text-success", {translate("gallery-sample")} }
                    }
                },
                Story::ShellCode => rsx! {
                    ShellCode { source: "vmux build ui-gallery\ngit status --short" }
                    ShellCode { source: "vmux://ui/composer", inline: true }
                },
                Story::ErrorState => rsx! {
                    ErrorState { message: translate("gallery-sample"),
                        on_retry: move |_| { let _ = send(&GalleryClickRequest { revision, label: "ErrorState.retry".into() }); },
                    }
                },
                Story::Filter => rsx! {
                    FilterTrigger { active: state.checked, label: "FilterTrigger",
                        onclick: move |_| { let _ = send(&GalleryCheckedRequest { revision, checked: !state.checked }); },
                    }
                    FilterPill { label: "FilterPill", dot: "bg-success", clear_label: translate("gallery-close"),
                        onclear: move |_| { let _ = send(&GalleryClickRequest { revision, label: "FilterPill.clear".into() }); },
                    }
                    FilterMenu { title: "FilterMenu",
                        for choice in ["one", "two", "three"] {
                            FilterOption { label: translate(&format!("gallery-option-{choice}")), detail: "FilterOption", next: choice == "three",
                                onclick: move |_| { let _ = send(&GalleryChoiceRequest { revision, choice: choice.into() }); },
                            }
                        }
                    }
                },
                Story::Icon => rsx! {
                    div { class: "flex flex-wrap items-center gap-6",
                        Icon { class: "size-6", path { d: "M12 5v14M5 12h14" } }
                        LineIconView { icon: LineIcon::Plus, class: "size-6" }
                        LineIconView { icon: LineIcon::Copy, class: "size-6" }
                        LineIconView { icon: LineIcon::Upload, class: "size-6" }
                        BuiltinIconView { icon: vmux_api::BuiltinIcon::Layers, class: "size-6" }
                        GitIconView { class: "size-6" }
                        GitSymbolView { symbol: GitSymbol::Branch, class: "size-6" }
                        PageIconView { icon: Default::default(), url: "vmux://ui/", img_class: "size-6", icon_class: "size-6" }
                    }
                },
                Story::Motion => rsx! {
                    Button { variant: ButtonVariant::Secondary,
                        onclick: move |_| { let _ = send(&GalleryCheckedRequest { revision, checked: !state.checked }); },
                        "expanded: {state.checked}"
                    }
                    ContentTransition { class: "rounded-lg bg-foreground/5 p-4", "ContentTransition" }
                    Collapsible { expanded: state.checked, content_class: "rounded-lg bg-foreground/5 p-4", "Collapsible" }
                    Collapse { leaving: !state.checked, "Collapse" }
                },
                Story::Notice => rsx! {
                    for kind in [NoticeKind::Info, NoticeKind::Warning, NoticeKind::Error] {
                        Notice { kind, message: translate("gallery-sample"),
                            on_dismiss: move |_| { let _ = send(&GalleryClickRequest { revision, label: "Notice.dismiss".into() }); },
                        }
                    }
                    Button { variant: ButtonVariant::Secondary,
                        onclick: move |_| { let _ = send(&GalleryCheckedRequest { revision, checked: !state.checked }); },
                        "floating: {state.checked}"
                    }
                    if state.checked {
                        Notice { floating: true, message: translate("gallery-sample"),
                            on_dismiss: move |_| { let _ = send(&GalleryCheckedRequest { revision, checked: false }); },
                        }
                    }
                },
                Story::Page => rsx! {
                    div { class: "flex h-80 flex-col rounded-lg bg-foreground/5",
                        PageToolbarRow {
                            PageSidebarToggle { open: state.checked, label: "PageSidebarToggle",
                                ontoggle: move |_| { let _ = send(&GalleryCheckedRequest { revision, checked: !state.checked }); },
                            }
                            "PageToolbarRow"
                        }
                        PageHeader { "PageHeader" }
                        PageContent { "PageContent" }
                    }
                },
                Story::StartHero => rsx! {
                    div { class: "relative isolate overflow-hidden rounded-lg p-8",
                        StartBackdrop {}
                        StartHero { {translate("gallery-sample")} }
                    }
                },
                Story::CopyButton => rsx! {
                    CopyButton {
                        text: "vmux://ui/copy".to_string(),
                        label: translate("common-copy"),
                    }
                },
                Story::Kbd => rsx! {
                    div { class: "flex flex-wrap items-center gap-4",
                        Kbd { label: "Cmd+K".to_string() }
                        KeySequence { keys: vec!["Ctrl+B".to_string(), "V".to_string()] }
                    }
                },
                Story::LiveViewMenu => rsx! {
                    div { class: "relative h-48",
                        LiveViewMenu {
                            terminal: state.checked,
                            editor: true,
                            browser: false,
                            on_change: move |(terminal, _, _)| {
                                let _ = send(&GalleryCheckedRequest {
                                    revision,
                                    checked: terminal,
                                });
                            },
                        }
                    }
                },
                Story::Popup => rsx! {
                    div { class: "rounded-lg border border-border bg-popover p-4 text-xs text-foreground shadow-md",
                        "{Surface::Dropdown.kind()}"
                    }
                },
                Story::Resize => rsx! {
                    div { class: "relative flex h-24 w-64 items-center justify-center rounded-lg border border-border bg-card",
                        span { class: "text-xs text-muted-foreground", "ColumnResizeHandle" }
                        ColumnResizeHandle {
                            active: state.checked,
                            on_start: move |_| {
                                let _ = send(&GalleryCheckedRequest {
                                    revision,
                                    checked: !state.checked,
                                });
                            },
                        }
                    }
                },
                Story::Tooltip => rsx! {
                    Tooltip { label: translate("gallery-sample"),
                        Button { variant: ButtonVariant::Secondary, "Tooltip" }
                    }
                },
                _ => rsx! {},
            }
        }
    }
}

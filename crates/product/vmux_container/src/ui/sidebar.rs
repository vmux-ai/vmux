use dioxus::prelude::*;
use vmux_api::BuiltinIcon;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::manager::ManagerIconButton;
use vmux_ui::components::motion::Collapsible;
use vmux_ui::components::sheet::SheetHeaderChevron;
use vmux_ui::components::tree_row::TreeRowAccent;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{BuiltinIconView, LineIcon, LineIconView};

use crate::event::{ContainerChangeOperation, ContainerEntry, ContainerUiState};

use super::controls::{Controls, Intent};
use super::details::{Empty, ListSkeleton, StateDot, StateLabel};
use super::navigation::{Catalog, Group, Level};

#[component]
pub(super) fn ContainerSheet(
    selected: String,
    level: Level,
    onselect: EventHandler<String>,
    onlevel: EventHandler<Level>,
    onsettings: EventHandler<()>,
) -> Element {
    let snapshot = ContainerUiState::from(use_context::<Controls>());
    let mut expanded = use_signal(|| true);
    rsx! {
        div { class: "flex h-full min-h-0 flex-col overflow-hidden bg-background font-sans text-xs text-foreground",
            div { class: "flex h-8 shrink-0 items-center gap-1 px-1",
                LevelLink { value: Level::Vm, selected: level == Level::Vm, onselect: onlevel }
                EngineToolbar { compact: true, start: bool::from(&snapshot), icon_only: true, onsettings }
            }
            div { class: "min-h-0 flex-1 overflow-y-auto pl-3",
                div { class: "flex h-8 items-center px-1",
                    LevelLink { value: Level::Docker, selected: level == Level::Docker, onselect: onlevel }
                }
                div { class: "min-h-0 pl-3",
                    div { class: "group flex min-h-8 items-center px-1",
                        LevelLink {
                            value: Level::Containers, selected: level == Level::Containers && selected.is_empty(), onselect: onlevel,
                            trailing: rsx! { SheetHeaderChevron { expanded: expanded(), label: translate(if expanded() { "common-collapse" } else { "common-expand" }), subtle: true, onclick: move |_| expanded.set(!expanded()) } },
                        }
                    }
                    Collapsible { expanded: expanded(),
                        div { class: "space-y-2 pb-3 pl-2", aria_hidden: !expanded(), inert: (!expanded()).then_some(""),
                            if !snapshot.inventory_ready && !snapshot.inventory_error.is_empty() {
                                Empty { title: translate("container-inventory-error"), description: snapshot.inventory_error.clone() }
                            } else if !snapshot.inventory_ready && bool::from(&snapshot) {
                                ListSkeleton {}
                            } else if snapshot.inventory_ready && snapshot.containers.is_empty() {
                                Empty { title: translate("container-empty-title"), description: String::new() }
                            } else {
                                for group in Catalog::from(snapshot.containers.as_slice()).0 {
                                    ContainerGroup { key: "{group.name}", group, selected: selected.clone(), busy: snapshot.busy, onselect }
                                }
                            }
                        }
                    }
                }
            }
            if snapshot.inventory_ready && !snapshot.inventory_error.is_empty() {
                p { class: "shrink-0 px-2.5 py-2 text-[10px] text-destructive", role: "status",
                    title: snapshot.inventory_error.clone(), {translate("container-inventory-error")}
                }
            }
        }
    }
}

#[component]
fn LevelLink(
    value: Level,
    selected: bool,
    onselect: EventHandler<Level>,
    #[props(default = rsx! {})] trailing: Element,
) -> Element {
    let accent = <&str>::from(TreeRowAccent::from((selected, false)));
    rsx! {
        div { class: "group flex h-7 min-w-0 flex-1 items-center rounded-md pr-1 {accent}",
            button {
                r#type: "button", class: "flex h-full min-w-0 flex-1 items-center gap-2 px-2 text-left text-xs",
                aria_label: String::from(value), aria_selected: selected, onclick: move |_| onselect.call(value),
                BuiltinIconView { icon: BuiltinIcon::from(value), class: "size-3.5 shrink-0 text-muted-foreground" }
                span { class: "truncate", {String::from(value)} }
            }
            {trailing}
        }
    }
}

#[component]
fn EngineToolbar(
    #[props(default)] compact: bool,
    #[props(default = true)] settings: bool,
    #[props(default)] start: bool,
    #[props(default)] icon_only: bool,
    onsettings: EventHandler<()>,
) -> Element {
    let controls = use_context::<Controls>();
    let snapshot = ContainerUiState::from(controls);
    let vm_state = <&str>::from(&snapshot);
    let engine_busy = controls.state.read().busy
        || controls
            .pending
            .read()
            .as_ref()
            .is_some_and(|pending| matches!(pending.intent, Intent::Start | Intent::Stop));
    let starting = controls.state.read().starting
        || controls.pending.read().as_ref().is_some_and(|pending| {
            matches!(
                pending.intent,
                Intent::Start
                    | Intent::Containers {
                        operation: ContainerChangeOperation::Start,
                        ..
                    }
            )
        });
    rsx! {
        div { class: if compact { "flex shrink-0 items-center gap-2" } else { "flex h-8 items-center justify-end gap-2 px-3" },
            if matches!(vm_state, "starting" | "stopping") {
                StateLabel { state: vm_state.to_string() }
            }
            if snapshot.starting || (snapshot.running && !snapshot.stopping) {
                Button {
                    size: if icon_only { ButtonSize::Icon } else { ButtonSize::Xs }, variant: ButtonVariant::Ghost,
                    class: if icon_only { "p-0" } else { "h-7 gap-2 whitespace-nowrap px-1.5" },
                    title: translate("container-stop"), aria_label: translate("container-stop"),
                    disabled: engine_busy && !starting,
                    onclick: move |_| {
                        let _ = Controls::from((controls, Intent::Stop));
                    },
                    LineIconView { icon: LineIcon::Pause, class: "size-3.5" }
                    if !icon_only { span { {translate("container-stop-vm")} } }
                }
            } else if start && !snapshot.stopping {
                Button {
                    size: if icon_only { ButtonSize::Icon } else { ButtonSize::Xs }, variant: ButtonVariant::Ghost,
                    class: if icon_only { "p-0" } else { "h-7 gap-2 whitespace-nowrap px-1.5" },
                    title: translate("container-start"), aria_label: translate("container-start"),
                    disabled: engine_busy || !snapshot.supported || snapshot.data_directory.is_empty(),
                    onclick: move |_| {
                        let _ = Controls::from((controls, Intent::Start));
                    },
                    LineIconView { icon: LineIcon::Play, class: "size-3.5" }
                    if !icon_only { span { {translate("container-start-vm")} } }
                }
            }
            if settings {
                ManagerIconButton {
                    label: translate("container-settings"), disabled: snapshot.data_directory.is_empty(),
                    onclick: move |_| onsettings.call(()),
                    LineIconView { icon: LineIcon::Wrench, class: "size-3.5" }
                }
            }
        }
    }
}

#[component]
fn ContainerGroup(
    group: Group,
    selected: String,
    busy: bool,
    onselect: EventHandler<String>,
) -> Element {
    let mut expanded = use_signal(|| true);
    let group_id = format!("project:{}", group.name);
    let running = group
        .entries
        .iter()
        .filter(|entry| matches!(entry.state.as_str(), "running" | "restarting" | "paused"))
        .count();
    let count = group.entries.len();
    let mut ids = Vec::new();
    let progress = group
        .entries
        .iter()
        .find(|entry| matches!(entry.state.as_str(), "starting" | "stopping" | "restarting"))
        .map(|entry| entry.state.clone());
    for entry in &group.entries {
        ids.push(entry.id.clone());
    }
    let operation = if running < count {
        ContainerChangeOperation::Start
    } else {
        ContainerChangeOperation::Stop
    };
    let label = translate(if running < count {
        "container-start-all"
    } else {
        "container-stop-all"
    });
    let description = translate_with(
        if running < count {
            "container-start-group"
        } else {
            "container-stop-group"
        },
        &[("group", TranslationValue::String(&group.name))],
    );
    let accent = <&str>::from(TreeRowAccent::from((selected == group_id, false)));
    rsx! {
        section { class: "space-y-1",
            if !group.name.is_empty() {
                div { class: "group rounded-md px-1 py-1 {accent}",
                    div { class: "flex min-h-7 items-center",
                        button { r#type: "button", class: "flex min-w-0 flex-1 items-center gap-2 px-1 py-1 text-left text-xs", title: group.name.clone(), onclick: move |_| onselect.call(group_id.clone()),
                            LineIconView { icon: LineIcon::Package, class: "size-3.5 shrink-0 text-primary/70" }
                            span { class: "min-w-0 flex-1 break-words font-medium", "{group.name}" }
                        }
                        SheetHeaderChevron { expanded: expanded(), label: group.name.clone(), subtle: true, onclick: move |_| expanded.set(!expanded()) }
                    }
                    div { class: "flex flex-wrap items-center gap-x-3 gap-y-1 pb-1 pl-6 text-[10px]",
                        span { class: "shrink-0 tabular-nums text-muted-foreground/60", "{running}/{count}" }
                        if let Some(state) = progress {
                            StateLabel { state }
                        } else {
                            OperationButton { ids, operation, label, description, disabled: busy }
                        }
                    }
                }
            } else {
                h2 { class: "flex h-7 items-center px-2 text-[10px] font-medium text-muted-foreground/65", {translate("container-standalone")} }
            }
            Collapsible { expanded: expanded(),
                div { class: if group.name.is_empty() { "space-y-1" } else { "space-y-1 pl-4" }, aria_hidden: !expanded(), inert: (!expanded()).then_some(""),
                    for entry in group.entries {
                        ContainerRow { key: "{entry.id}", selected: selected == entry.id, entry, busy, onselect }
                    }
                }
            }
        }
    }
}

#[component]
fn ContainerRow(
    entry: ContainerEntry,
    selected: bool,
    busy: bool,
    onselect: EventHandler<String>,
) -> Element {
    let row_id = entry.id.clone();
    let keyboard_id = entry.id.clone();
    let operation_id = entry.id.clone();
    let running = matches!(entry.state.as_str(), "running" | "restarting" | "paused");
    let accent = <&str>::from(TreeRowAccent::from((selected, false)));
    let title = if entry.service.is_empty() {
        entry.name.clone()
    } else {
        entry.service.clone()
    };
    rsx! {
        div {
            class: "group relative flex cursor-pointer items-center gap-2 rounded-md px-2 py-1.5 outline-none transition-colors duration-100 {accent}",
            role: "button", tabindex: "0", aria_selected: selected, aria_label: entry.name.clone(),
            onclick: move |_| onselect.call(row_id.clone()),
            onkeydown: move |event| { if event.key() == Key::Enter || event.key() == Key::Character(" ".into()) { event.prevent_default(); onselect.call(keyboard_id.clone()); } },
            StateDot { state: entry.state.clone() }
            div { class: "min-w-0 flex-1",
                div { class: "truncate text-xs font-medium text-foreground/90", "{title}" }
                div { class: "mt-0.5 truncate text-[10px] text-muted-foreground/60", "{entry.image}" }
            }
            if matches!(entry.state.as_str(), "starting" | "stopping" | "restarting") {
                span { class: "text-[10px] text-muted-foreground", {translate(if entry.state == "starting" { "container-state-starting" } else if entry.state == "stopping" { "container-phase-stopping" } else { "container-state-restarting" })} }
            } else {
                div { class: "pointer-events-none absolute right-1 top-1/2 -translate-y-1/2 rounded-md bg-background opacity-0 transition-opacity group-hover:pointer-events-auto group-hover:opacity-100 group-focus-within:pointer-events-auto group-focus-within:opacity-100",
                    onkeydown: move |event| event.stop_propagation(),
                    OperationButton {
                        ids: vec![operation_id], operation: if running { ContainerChangeOperation::Stop } else { ContainerChangeOperation::Start },
                        label: translate(if running { "container-stop-container" } else { "container-start-container" }),
                        description: String::new(), disabled: busy, show_label: false,
                    }
                }
            }
        }
    }
}

#[component]
fn OperationButton(
    ids: Vec<String>,
    operation: ContainerChangeOperation,
    label: String,
    description: String,
    disabled: bool,
    #[props(default = true)] show_label: bool,
) -> Element {
    let controls = use_context::<Controls>();
    let description = if description.is_empty() {
        label.clone()
    } else {
        description
    };
    rsx! {
        Button {
            size: if show_label { ButtonSize::Xs } else { ButtonSize::Icon }, variant: ButtonVariant::Ghost,
            class: if show_label { "h-7 shrink-0 gap-1.5 whitespace-nowrap px-1.5 text-[10px]" } else { "shrink-0 p-0" },
            title: description.clone(), aria_label: description, disabled,
            onclick: move |event: MouseEvent| {
                event.stop_propagation();
                let _ = Controls::from((
                    controls,
                    Intent::Containers {
                        ids: ids.clone(),
                        operation,
                    },
                ));
            },
            LineIconView { icon: if operation == ContainerChangeOperation::Stop { LineIcon::Pause } else { LineIcon::Play }, class: "size-3" }
            if show_label { span { "{label}" } }
        }
    }
}

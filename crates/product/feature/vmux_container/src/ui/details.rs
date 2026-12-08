use dioxus::prelude::*;
use vmux_api::BuiltinIcon;
use vmux_api::command_bar::{OpenRequest, PromptRequest};
use vmux_api::open_target::OpenTarget;
use vmux_ui::components::badge::Badge;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::input::{Input, InputSize};
use vmux_ui::components::manager::{ManagerDetailField, ManagerDetailFieldLayout};
use vmux_ui::components::progress::LoadingIcon;
use vmux_ui::hooks::{send, use_ui_state};
use vmux_ui::i18n::translate;
use vmux_ui::icon::{BuiltinIconView, LineIcon, LineIconView};

use crate::event::{ContainerEntry, ContainerInspectRequest, ContainerPort};
use crate::explorer::{ContainerLogFilterRequest, ContainerLogFilterUiState, LogHighlightPattern};

use super::controls::Controls;
use super::navigation::Level;

#[component]
pub(super) fn Overview(level: Level) -> Element {
    let snapshot = Controls::current().snapshot();
    let loaded = !snapshot.data_directory.is_empty();
    rsx! {
        div { class: "min-h-0 flex-1 overflow-auto px-4 py-5",
            div { class: "max-w-2xl",
                div { class: "mb-7 flex items-center gap-3",
                    BuiltinIconView { icon: if level == Level::Vm { BuiltinIcon::Computer } else { BuiltinIcon::Docker }, class: "size-8 shrink-0 text-muted-foreground" }
                    div {
                        h1 { class: "text-sm font-medium text-foreground", {translate(if level == Level::Vm { "container-vm" } else { "container-engine" })} }
                        p { class: "mt-1 text-xs text-muted-foreground/65", {translate(if loaded && !snapshot.supported { "container-unsupported" } else { "container-description" })} }
                    }
                }
                dl { class: "space-y-5",
                    Info { label: translate("container-status"),
                        if loaded { StateLabel { state: snapshot.vm_state().to_string() } }
                        else { div { class: "h-4 w-20 animate-pulse rounded bg-muted/40" } }
                    }
                    if level == Level::Vm {
                        Info { label: translate("container-cpus"),
                            if loaded { span { "{snapshot.cpus}" } }
                            else { div { class: "h-4 w-10 animate-pulse rounded bg-muted/40" } }
                        }
                        Info { label: translate("container-memory"),
                            if loaded { span { "{snapshot.memory_mib}" } }
                            else { div { class: "h-4 w-16 animate-pulse rounded bg-muted/40" } }
                        }
                        Info { label: translate("container-shared-directory"),
                            if loaded { code { class: "break-all text-xs", "{snapshot.shared_directory}" } }
                            else { div { class: "h-4 w-64 max-w-full animate-pulse rounded bg-muted/40" } }
                        }
                    } else {
                        Info { label: translate("container-docker-socket"), code { class: "break-all text-xs", "unix://{snapshot.socket}" } }
                        Info { label: translate("container-title"),
                            if snapshot.inventory_ready { span { "{snapshot.containers.len()}" } }
                            else { div { class: "h-4 w-10 animate-pulse rounded bg-muted/40" } }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn Details(
    selection: String,
    entries: Vec<ContainerEntry>,
    panel: String,
    onselect: EventHandler<String>,
) -> Element {
    let controls = Controls::current();
    let snapshot = controls.snapshot();
    let log_filter = use_ui_state::<ContainerLogFilterUiState>().state;
    let group = selection.strip_prefix("project:").map(str::to_string);
    let mut members = Vec::new();
    for entry in entries {
        if group.as_ref().is_some_and(|group| entry.project == *group) || entry.id == selection {
            members.push(entry);
        }
    }
    if members.is_empty() {
        return rsx! { Empty { title: translate("container-no-selection"), description: String::new() } };
    }
    let pattern_text = log_filter.read().pattern.clone();
    let matched_lines = LogHighlightPattern(&pattern_text).matching_lines(&snapshot.container_logs);
    let regex_invalid = matched_lines.is_err();
    let match_count = matched_lines.as_ref().map_or(0, Vec::len);
    let send_excerpt = matched_lines
        .as_ref()
        .map(|lines| {
            let start = lines.len().saturating_sub(40);
            lines[start..].join("\n")
        })
        .unwrap_or_else(|_| snapshot.container_logs.clone());
    let container_label = members[0].name.clone();
    rsx! {
        if panel == "logs" && group.is_none() {
            if !snapshot.available() {
                Empty { title: translate("container-service-not-running"), description: String::new() }
            } else {
                div { class: "flex min-h-0 flex-1 flex-col px-4 py-3",
                    div { class: "mb-2 flex shrink-0 flex-wrap items-center gap-2 text-[10px] text-muted-foreground/65",
                        StateDot { state: "running" }
                        span { {translate("container-live")} }
                        div { class: "w-48 sm:w-64",
                            Input {
                                value: pattern_text.clone(),
                                size: InputSize::Sm,
                                placeholder: translate("logs-regex-placeholder"),
                                oninput: move |event: FormEvent| {
                                    let _ = send(&ContainerLogFilterRequest {
                                        pattern: event.value(),
                                    });
                                },
                            }
                        }
                        if !pattern_text.trim().is_empty() {
                            if regex_invalid {
                                Badge { {translate("logs-regex-invalid")} }
                            } else {
                                Badge { "{match_count}" }
                            }
                        }
                        div { class: "flex-1" }
                        Button {
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            disabled: send_excerpt.trim().is_empty(),
                            onclick: move |_| {
                                let text = format!(
                                    "Investigate these logs from container `{container_label}`:\n```\n{send_excerpt}\n```"
                                );
                                let _ = send(&PromptRequest {
                                    text,
                                    target_url: None,
                                    attachments: Vec::new(),
                                });
                            },
                            {translate("logs-send-to-session")}
                        }
                        Button { size: ButtonSize::Sm, variant: ButtonVariant::Ghost, onclick: move |_| { let _ = send(&ContainerInspectRequest { id: selection.clone(), logs: true }); }, {translate("container-refresh-logs")} }
                    }
                    if snapshot.log_id != members[0].id || !snapshot.container_logs_ready {
                        div { class: "flex-1 space-y-2 rounded-lg border border-border/60 bg-card/45 p-3",
                            div { class: "h-3 w-3/4 animate-pulse rounded bg-muted/40" }
                            div { class: "h-3 w-1/2 animate-pulse rounded bg-muted/30" }
                        }
                    } else if !snapshot.container_log_error.is_empty() {
                        p { class: "text-xs text-destructive", "{snapshot.container_log_error}" }
                    } else if snapshot.container_logs.is_empty() {
                        p { class: "rounded-lg border border-border/60 bg-card/45 p-4 text-xs text-muted-foreground/60", {translate("container-log-empty")} }
                    } else {
                        HighlightedLogsView {
                            logs: snapshot.container_logs.clone(),
                            pattern: pattern_text,
                        }
                    }
                }
            }
        } else if group.is_some() {
            div { class: "min-h-0 flex-1 overflow-auto px-4 py-3",
                if panel == "logs" { p { class: "mb-3 text-xs text-muted-foreground/65", {translate("container-group-logs")} } }
                div { class: "overflow-hidden rounded-lg border border-border/60 bg-card/45 divide-y divide-border/50",
                    for member in members {
                        div { key: "{member.id}", class: "flex w-full min-w-0 items-center gap-3 px-3 py-2.5 transition-colors hover:bg-foreground/[0.03]",
                            button { r#type: "button", class: "flex min-w-0 flex-1 items-center gap-3 text-left", onclick: move |_| onselect.call(member.id.clone()),
                                StateDot { state: member.state.clone() }
                                span { class: "min-w-0 flex-1 truncate text-xs font-medium text-foreground", "{member.service}" }
                                span { class: "max-w-[45%] shrink-0 truncate font-mono text-[10px] text-muted-foreground/65", "{member.image}" }
                            }
                            if member.state == "running" && !member.ports.is_empty() {
                                PortLinks { ports: member.ports.clone() }
                            }
                        }
                    }
                }
            }
        } else {
            div { class: "min-h-0 flex-1 overflow-auto px-4 py-3",
                dl { class: "space-y-5",
                    Info { label: translate("container-status"),
                        div { class: "flex flex-wrap items-center gap-x-2 gap-y-1",
                            StateLabel { state: members[0].state.clone() }
                            span { class: "text-[11px] text-muted-foreground/55", "{members[0].status}" }
                        }
                    }
                    Info { label: translate("container-image"), code { class: "break-all text-xs", "{members[0].image}" } }
                    if !members[0].project.is_empty() {
                        Info { label: translate("container-project"), span { "{members[0].project}" } }
                        Info { label: translate("container-service"), span { "{members[0].service}" } }
                    }
                    Info { label: translate("container-ports"), PortLinks { ports: members[0].ports.clone() } }
                }
            }
        }
    }
}

#[component]
fn HighlightedLogsView(logs: String, pattern: String) -> Element {
    let highlighter = LogHighlightPattern(&pattern);
    rsx! {
        div { class: "min-h-0 flex-1 overflow-auto rounded-lg border border-border/60 bg-card/45 p-3 font-mono text-[11px] leading-relaxed text-foreground/85",
            for (line_idx, line) in logs.lines().enumerate() {
                div { key: "{line_idx}", class: "whitespace-pre-wrap break-all",
                    for (seg_idx, (chunk, matched)) in highlighter
                        .split_line(line)
                        .unwrap_or_else(|_| vec![(line.to_string(), false)])
                        .into_iter()
                        .enumerate()
                    {
                        if matched {
                            mark { key: "{seg_idx}", class: "rounded bg-warning/25 px-0.5 text-foreground", "{chunk}" }
                        } else {
                            span { key: "{seg_idx}", "{chunk}" }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn PortLinks(ports: Vec<ContainerPort>) -> Element {
    if ports.is_empty() {
        return rsx! { span { class: "text-xs text-muted-foreground/55", {translate("container-no-ports")} } };
    }
    rsx! {
        div { class: "flex flex-wrap gap-2",
            for port in ports {
                if port.protocol == "tcp" {
                    a { href: "http://localhost:{port.host}", class: "inline-flex items-center gap-1.5 rounded-md border border-border/70 bg-card/70 px-2 py-1 font-mono text-[11px] text-foreground transition-colors hover:border-foreground/25 hover:bg-foreground/[0.05]",
                        onclick: move |event| { event.prevent_default(); let _ = send(&OpenRequest { value: format!("http://localhost:{}", port.host), open: Some(OpenTarget::InNewTab) }); },
                        "localhost:{port.host}", LineIconView { icon: LineIcon::ExternalLink, class: "size-3 text-muted-foreground" }
                    }
                } else { code { class: "text-xs", "{port.host} → {port.guest}/{port.protocol}" } }
            }
        }
    }
}

#[component]
fn Info(label: String, children: Element) -> Element {
    rsx! {
        ManagerDetailField {
            label,
            layout: ManagerDetailFieldLayout::Definition,
            {children}
        }
    }
}

#[component]
pub(super) fn Empty(
    title: String,
    description: String,
    #[props(default)] pending: bool,
    #[props(default)] children: Element,
) -> Element {
    rsx! {
        div { class: "flex min-h-0 flex-1 items-center justify-center px-4 py-8", aria_busy: pending,
            div { class: "max-w-sm text-center",
                if pending { LoadingIcon { class: "mx-auto mb-4 size-6 text-primary/65" } }
                else { LineIconView { icon: LineIcon::Package, class: "mx-auto mb-4 size-6 text-muted-foreground/35" } }
                h2 { class: "text-sm font-medium text-foreground/85", "{title}" }
                if !description.is_empty() { p { class: "mt-2 text-xs leading-relaxed text-muted-foreground/65", "{description}" } }
                div { class: "mt-5 flex justify-center gap-2", {children} }
            }
        }
    }
}

#[component]
pub(super) fn ListSkeleton() -> Element {
    rsx! { div { class: "space-y-3 p-2",
        for index in 0..4 { div { key: "{index}", class: "space-y-2", div { class: "h-3 w-3/4 animate-pulse rounded bg-muted/40" } div { class: "h-2 w-1/2 animate-pulse rounded bg-muted/25" } } }
    } }
}

#[component]
pub(super) fn StateDot(state: String) -> Element {
    if matches!(state.as_str(), "starting" | "stopping" | "restarting") {
        return rsx! { LoadingIcon { class: "size-3 shrink-0" } };
    }
    let class = match state.as_str() {
        "running" => "bg-success",
        "paused" => "bg-warning",
        "starting" | "stopping" | "restarting" => "animate-pulse bg-primary",
        "dead" => "bg-destructive",
        _ => "bg-muted-foreground/35",
    };
    rsx! { span { class: "size-1.5 shrink-0 rounded-full {class}", aria_hidden: true } }
}

#[component]
pub(super) fn StateLabel(state: String) -> Element {
    let key = match state.as_str() {
        "starting" => "container-state-starting".to_string(),
        "stopping" => "container-phase-stopping".to_string(),
        "running" | "paused" | "exited" | "created" | "restarting" | "dead" | "removing" => {
            format!("container-state-{state}")
        }
        _ => "container-state-unknown".to_string(),
    };
    rsx! { span { class: "inline-flex items-center gap-2", StateDot { state } {translate(&key)} } }
}

#[component]
pub(super) fn ErrorText(message: String) -> Element {
    let text = match message.as_str() {
        "container-config-running" => translate(&message),
        _ => message,
    };
    rsx! { span { "{text}" } }
}

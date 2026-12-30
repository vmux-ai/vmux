use dioxus::prelude::*;
use vmux_api::BuiltinIcon;
use vmux_api::command_bar::{OpenRequest, PromptRequest};
use vmux_api::open_target::OpenTarget;
use vmux_ui::components::badge::Badge;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::collection_toolbar::CollectionToolbar;
use vmux_ui::components::manager::{ManagerDetailField, ManagerDetailFieldLayout};
use vmux_ui::components::progress::LoadingIcon;
use vmux_ui::components::stream_log_viewer::{LogLevel, StreamLogLine, StreamLogViewer};
use vmux_ui::hooks::{send, use_ui_state};
use vmux_ui::i18n::translate;
use vmux_ui::icon::{BuiltinIconView, LineIcon, LineIconView};

use crate::event::{ContainerEntry, ContainerInspectRequest, ContainerPort, ContainerUiState};
use crate::explorer::{ContainerLogFilterRequest, ContainerLogFilterUiState, LogHighlightPattern};

use super::controls::Controls;
use super::navigation::Level;

#[component]
pub(super) fn Overview(level: Level) -> Element {
    let snapshot = ContainerUiState::from(use_context::<Controls>());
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
                        if loaded { StateLabel { state: <&str>::from(&snapshot).to_string() } }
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
    let controls = use_context::<Controls>();
    let snapshot = ContainerUiState::from(controls);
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
    rsx! {
        if panel == "logs" && group.is_none() {
            if !bool::from(&snapshot) {
                Empty { title: translate("container-service-not-running"), description: String::new() }
            } else {
                ContainerLogsPanel {
                    selection,
                    container_id: members[0].id.clone(),
                    container_label: members[0].name.clone(),
                    log_id: snapshot.log_id.clone(),
                    logs_ready: snapshot.container_logs_ready,
                    log_error: snapshot.container_log_error.clone(),
                    logs: snapshot.container_logs.clone(),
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

struct ContainerLogStream<'a> {
    logs: &'a str,
    pattern: &'a str,
    use_regex: bool,
}

impl From<ContainerLogStream<'_>> for Vec<StreamLogLine> {
    fn from(input: ContainerLogStream<'_>) -> Self {
        let compiled = LogHighlightPattern::try_from(input.pattern).ok();
        let regex = compiled.as_ref().and_then(|matcher| matcher.0.as_ref());
        let mut lines = Vec::new();
        for (idx, raw) in input.logs.lines().enumerate() {
            if input.use_regex
                && let Some(regex) = regex
                && !regex.is_match(raw)
            {
                continue;
            }
            let upper = raw.to_ascii_uppercase();
            let level =
                if upper.contains("ERROR") || upper.contains("FATAL") || upper.contains("FAIL") {
                    LogLevel::Error
                } else if upper.contains("WARN") {
                    LogLevel::Warn
                } else if upper.contains("DEBUG") {
                    LogLevel::Debug
                } else if upper.contains("TRACE") {
                    LogLevel::Trace
                } else {
                    LogLevel::Info
                };
            lines.push(StreamLogLine {
                id: idx as u64,
                line_number: idx + 1,
                timestamp: String::new(),
                level,
                source: String::new(),
                message: raw.to_string(),
            });
        }
        lines
    }
}

#[component]
fn ContainerLogsPanel(
    selection: String,
    container_id: String,
    container_label: String,
    log_id: String,
    logs_ready: bool,
    log_error: String,
    logs: String,
) -> Element {
    let log_filter = use_ui_state::<ContainerLogFilterUiState>().state;
    let pattern_text = log_filter.read().pattern.clone();
    let matched_lines: Result<Vec<&str>, String> =
        LogHighlightPattern::try_from(pattern_text.as_str()).map(|matcher| {
            logs.lines()
                .filter(|line| matcher.0.as_ref().is_none_or(|regex| regex.is_match(line)))
                .collect()
        });
    let regex_invalid = matched_lines.is_err();
    let match_count = matched_lines.as_ref().map_or(0, Vec::len);
    let total_lines = logs.lines().count();
    let send_excerpt = matched_lines
        .as_ref()
        .map(|lines| {
            let start = lines.len().saturating_sub(40);
            lines[start..].join("\n")
        })
        .unwrap_or_else(|_| logs.clone());
    let loading = log_id != container_id || !logs_ready;
    let has_regex_meta = pattern_text.chars().any(|ch| {
        matches!(
            ch,
            '.' | '*' | '+' | '?' | '^' | '$' | '{' | '}' | '(' | ')' | '|' | '[' | ']' | '\\'
        )
    });
    let use_regex = has_regex_meta && !regex_invalid;
    let stream_lines = if loading || !log_error.is_empty() {
        Vec::new()
    } else {
        Vec::<StreamLogLine>::from(ContainerLogStream {
            logs: &logs,
            pattern: &pattern_text,
            use_regex,
        })
    };
    let viewer_query = if use_regex || regex_invalid {
        String::new()
    } else {
        pattern_text.clone()
    };

    rsx! {
        div { class: "flex min-h-0 flex-1 flex-col gap-2 px-4 py-3",
            CollectionToolbar {
                search_query: pattern_text.clone(),
                search_placeholder: translate("logs-regex-placeholder"),
                on_search_change: EventHandler::new(move |pattern| {
                    let _ = send(&ContainerLogFilterRequest { pattern });
                }),
                visible_count: (!regex_invalid).then_some(match_count),
                total_count: Some(total_lines),
                toolbar_label: translate("container-service-logs"),
                class: "rounded-lg border border-border-subtle".to_string(),
                trailing: Some(rsx! {
                    div { class: "flex items-center gap-1.5 text-[10px] text-muted-foreground/75",
                        StateDot { state: "running" }
                        span { {translate("container-live")} }
                    }
                    if !pattern_text.trim().is_empty() && regex_invalid {
                        Badge { {translate("logs-regex-invalid")} }
                    }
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
                    Button {
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Ghost,
                        onclick: move |_| {
                            let _ = send(&ContainerInspectRequest {
                                id: selection.clone(),
                                logs: true,
                            });
                        },
                        {translate("container-refresh-logs")}
                    }
                }),
            }
            if !log_error.is_empty() {
                p { class: "text-xs text-destructive", "{log_error}" }
            } else {
                StreamLogViewer {
                    lines: stream_lines,
                    search_query: viewer_query,
                    follow_tail: true,
                    streaming: loading,
                    empty_label: translate("container-log-empty"),
                    class: "min-h-0 flex-1".to_string(),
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

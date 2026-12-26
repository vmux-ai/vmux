use dioxus::prelude::*;
use vmux_ui::components::badge::Badge;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::collection_toolbar::{CollectionToolbar, FilterChip};
use vmux_ui::components::manager::{ManagerPage, ManagerSidebarItem};
use vmux_ui::components::master_detail_shell::MasterDetailShell;
use vmux_ui::components::page::PageContent;
use vmux_ui::components::page_address::PageBreadcrumbs;
use vmux_ui::components::structured_data_viewer::{StructuredDataViewer, StructuredValue};
use vmux_ui::hooks::{send, use_theme, use_ui_state};
use vmux_ui::i18n::translate;

use crate::{
    JobNodeView, SlashWorkflowRow, WorkflowCancelRequest, WorkflowRefreshRequest,
    WorkflowRunRequest, WorkflowSelectJobRequest, WorkflowSelectRequest, WorkflowStatus,
    WorkflowUiState,
};
use dag::DagBoard;
use logs::LogStream;

mod dag;
mod logs;

#[cfg(feature = "host")]
#[vmux_page::page(
    component = Page,
    states = [vmux_api::address::PageAddressUiState, vmux_ui::theme::ThemeUiState, crate::WorkflowUiState],
    subtree
)]
pub(crate) struct WorkflowPage;

struct WorkflowStatusKey(WorkflowStatus);

impl From<WorkflowStatusKey> for &'static str {
    fn from(status: WorkflowStatusKey) -> Self {
        match status.0 {
            WorkflowStatus::Idle => "workflows-status-idle",
            WorkflowStatus::Pending => "workflows-status-pending",
            WorkflowStatus::Running => "workflows-status-running",
            WorkflowStatus::Succeeded => "workflows-status-succeeded",
            WorkflowStatus::Failed => "workflows-status-failed",
            WorkflowStatus::Canceled => "workflows-status-canceled",
            WorkflowStatus::Skipped => "workflows-status-skipped",
        }
    }
}

struct JobStructuredView<'a>(&'a JobNodeView);

impl From<JobStructuredView<'_>> for StructuredValue {
    fn from(view: JobStructuredView<'_>) -> Self {
        let job = view.0;
        let needs = job
            .needs
            .iter()
            .cloned()
            .map(StructuredValue::String)
            .collect();
        let steps = job
            .steps
            .iter()
            .map(|step| {
                let duration = match step.duration_ms {
                    Some(ms) => StructuredValue::Number(ms.to_string()),
                    None => StructuredValue::Null,
                };
                let step_status_key: &'static str = WorkflowStatusKey(step.status).into();
                StructuredValue::Object(vec![
                    ("name".into(), StructuredValue::String(step.name.clone())),
                    (
                        "status".into(),
                        StructuredValue::String(translate(step_status_key)),
                    ),
                    ("duration_ms".into(), duration),
                ])
            })
            .collect();
        let job_status_key: &'static str = WorkflowStatusKey(job.status).into();
        StructuredValue::Object(vec![
            ("id".into(), StructuredValue::String(job.id.clone())),
            ("name".into(), StructuredValue::String(job.name.clone())),
            (
                "stage".into(),
                StructuredValue::Number((job.stage + 1).to_string()),
            ),
            (
                "status".into(),
                StructuredValue::String(translate(job_status_key)),
            ),
            ("needs".into(), StructuredValue::Array(needs)),
            ("steps".into(), StructuredValue::Array(steps)),
        ])
    }
}

#[component]
pub fn Page() -> Element {
    use_theme();
    let binding = use_ui_state::<WorkflowUiState>();
    let current = (binding.state)();
    let selected = current.selected_workflow.clone();
    let selected_job = current.selected_job.clone();
    let running = current.active_run_status == WorkflowStatus::Running;
    let status_key: &'static str = WorkflowStatusKey(current.active_run_status).into();
    let title = selected
        .clone()
        .unwrap_or_else(|| translate("workflows-title"));
    let job_chips: Vec<FilterChip> = current
        .jobs
        .iter()
        .map(|job| FilterChip {
            id: job.id.clone(),
            label: job.name.clone(),
            active: selected_job.as_deref() == Some(job.id.as_str()),
            count: Some(job.steps.len()),
        })
        .collect();
    let active_job_id = selected_job.clone();
    let inspected_job = selected_job
        .as_deref()
        .and_then(|id| current.jobs.iter().find(|job| job.id == id))
        .cloned();
    let inspector = inspected_job.map(|job| rsx! { WorkflowJobInspector { job } });

    rsx! {
        document::Title { {translate("workflows-title")} }
        ManagerPage {
            PageBreadcrumbs { state: current.address.clone() }
            MasterDetailShell {
                sidebar_width: 240,
                inspector_width: 300,
                sidebar_label: translate("workflows-title"),
                detail_label: title.clone(),
                mobile_detail_active: selected.is_some(),
                header: Some(rsx! {
                    CollectionToolbar {
                        toolbar_label: title.clone(),
                        filters: job_chips,
                        on_toggle_filter: EventHandler::new(move |job_id: String| {
                            let next = if active_job_id.as_deref() == Some(job_id.as_str()) {
                                None
                            } else {
                                Some(job_id)
                            };
                            let _ = send(&WorkflowSelectJobRequest { job_id: next });
                        }),
                        on_clear_filters: EventHandler::new(move |_| {
                            let _ = send(&WorkflowSelectJobRequest { job_id: None });
                        }),
                        visible_count: Some(current.jobs.len()),
                        total_count: Some(current.jobs.len()),
                        class: "border-b-0 bg-transparent".to_string(),
                        trailing: Some(rsx! {
                            WorkflowHeaderActions {
                                title: title.clone(),
                                status_key,
                                running,
                                selected: selected.clone(),
                                selected_job: selected_job.clone(),
                            }
                        }),
                    }
                }),
                sidebar: rsx! {
                    WorkflowSidebar { state: current.clone() }
                },
                detail: rsx! {
                    PageContent { content_class: "@container/workflow mx-auto w-full max-w-7xl space-y-4",
                        if let Some(error) = current.status_error.clone() {
                            div { class: "rounded-lg bg-destructive/15 px-3 py-2 text-xs text-destructive",
                                "{error}"
                            }
                        }
                        if !current.slash_workflows.is_empty() {
                            SlashWorkflowCards { workflows: current.slash_workflows.clone() }
                        }
                        DagBoard {
                            jobs: current.jobs.clone(),
                            selected_job: current.selected_job.clone(),
                        }
                        LogStream {
                            logs: current.logs.clone(),
                            streaming: running,
                        }
                    }
                },
                inspector,
            }
        }
    }
}

#[component]
fn WorkflowHeaderActions(
    title: String,
    status_key: &'static str,
    running: bool,
    selected: Option<String>,
    selected_job: Option<String>,
) -> Element {
    rsx! {
        h1 { class: "text-sm font-semibold text-foreground", "{title}" }
        Badge { class: "rounded-md bg-foreground/[0.06] px-2 py-1 text-[11px] text-foreground",
            {translate(status_key)}
        }
        Button {
            size: ButtonSize::Sm,
            variant: ButtonVariant::Ghost,
            onclick: move |_| {
                let _ = send(&WorkflowRefreshRequest { root: None });
            },
            {translate("workflows-refresh")}
        }
        if running {
            Button {
                size: ButtonSize::Sm,
                variant: ButtonVariant::Destructive,
                onclick: move |_| {
                    let _ = send(&WorkflowCancelRequest {});
                },
                {translate("workflows-cancel")}
            }
        } else if let Some(wf_id) = selected {
            {
                let all_id = wf_id.clone();
                rsx! {
                    if let Some(target_job) = selected_job {
                        Button {
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            onclick: move |_| {
                                let _ = send(&WorkflowRunRequest {
                                    workflow_id: wf_id.clone(),
                                    job_id: Some(target_job.clone()),
                                });
                            },
                            {translate("workflows-run-job")}
                        }
                    }
                    Button {
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Primary,
                        onclick: move |_| {
                            let _ = send(&WorkflowRunRequest {
                                workflow_id: all_id.clone(),
                                job_id: None,
                            });
                        },
                        {translate("workflows-run")}
                    }
                }
            }
        }
    }
}

#[component]
fn WorkflowJobInspector(job: JobNodeView) -> Element {
    let value = StructuredValue::from(JobStructuredView(&job));
    rsx! {
        div { class: "flex h-full min-h-0 flex-col",
            StructuredDataViewer {
                value,
                root_label: job.name,
                default_expanded_depth: 2,
                class: "min-h-0 flex-1 rounded-none ring-0".to_string(),
            }
        }
    }
}

#[component]
fn WorkflowSidebar(state: WorkflowUiState) -> Element {
    rsx! {
        div { class: "space-y-1 p-2",
            div { class: "px-2 py-1 text-[11px] font-medium uppercase tracking-wider text-muted-foreground",
                {translate("workflows-title")}
            }
            if state.workflows.is_empty() {
                div { class: "px-2 py-2 text-xs text-muted-foreground",
                    {translate("workflows-empty")}
                }
            } else {
                for wf in state.workflows.iter() {
                    {
                        let id = wf.id.clone();
                        let selected = state.selected_workflow.as_deref() == Some(wf.id.as_str());
                        rsx! {
                            ManagerSidebarItem {
                                key: "{wf.id}",
                                label: wf.name.clone(),
                                count: wf.job_count as usize,
                                show_count: true,
                                selected,
                                onclick: move |_| {
                                    let _ = send(&WorkflowSelectRequest {
                                        workflow_id: id.clone(),
                                    });
                                },
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn SlashWorkflowCards(workflows: Vec<SlashWorkflowRow>) -> Element {
    rsx! {
        section { class: "space-y-2",
            div { class: "grid gap-2 sm:grid-cols-2 lg:grid-cols-3",
                for wf in workflows {
                    {
                        let slash_cmd = format!("/{}", wf.slash);
                        let run_cmd = slash_cmd.clone();
                        rsx! {
                            div {
                                key: "{wf.id}",
                                class: "flex flex-col justify-between gap-2 rounded-lg border border-border/60 bg-card/45 p-3",
                                div { class: "space-y-1",
                                    div { class: "flex items-center justify-between gap-2",
                                        code { class: "font-mono text-xs font-semibold text-foreground", "{slash_cmd}" }
                                        Button {
                                            size: ButtonSize::Xs,
                                            variant: ButtonVariant::Secondary,
                                            onclick: move |_| {
                                                let _ = send(&vmux_api::command_bar::PromptRequest {
                                                    text: run_cmd.clone(),
                                                    target_url: None,
                                                    attachments: Vec::new(),
                                                });
                                            },
                                            {translate("workflows-run")}
                                        }
                                    }
                                    p { class: "text-xs font-medium text-foreground/90", "{wf.title}" }
                                    if !wf.description.is_empty() {
                                        p { class: "line-clamp-2 text-[11px] text-muted-foreground", "{wf.description}" }
                                    }
                                }
                                if !wf.tools.is_empty() {
                                    div { class: "flex flex-wrap gap-1",
                                        for tool in wf.tools {
                                            span { class: "rounded bg-foreground/[0.05] px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground", "{tool}" }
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

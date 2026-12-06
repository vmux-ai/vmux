#![allow(non_snake_case)]

use std::collections::BTreeMap;

use dioxus::prelude::component;
use dioxus::prelude::*;
use vmux_ui::components::badge::Badge;
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

use crate::{JobNodeView, WorkflowSelectJobRequest, WorkflowStatus};

#[component]
pub(super) fn DagBoard(jobs: Vec<JobNodeView>, selected_job: Option<String>) -> Element {
    if jobs.is_empty() {
        return rsx! {
            div { class: "rounded-xl bg-foreground/[0.03] p-6 text-xs text-muted-foreground",
                {translate("workflows-no-jobs")}
            }
        };
    }
    let mut by_stage: BTreeMap<u32, Vec<JobNodeView>> = BTreeMap::new();
    for job in jobs {
        by_stage.entry(job.stage).or_default().push(job);
    }

    rsx! {
        div { class: "flex gap-4 overflow-x-auto pb-2",
            for (stage, stage_jobs) in by_stage.into_iter() {
                div {
                    key: "stage-{stage}",
                    class: "flex min-w-[240px] flex-1 flex-col gap-3 rounded-xl bg-foreground/[0.025] p-3",
                    div { class: "text-[11px] font-medium uppercase tracking-wider text-muted-foreground",
                        {translate_with("workflows-stage", &[("stage", TranslationValue::Number((stage + 1) as i64))])}
                    }
                    for job in stage_jobs {
                        JobCard {
                            key: "{job.id}",
                            job: job.clone(),
                            selected: selected_job.as_deref() == Some(job.id.as_str()),
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn JobCard(job: JobNodeView, selected: bool) -> Element {
    let job_id = job.id.clone();
    let card_class = if selected {
        "w-full rounded-lg bg-primary/10 p-3 text-left ring-1 ring-inset ring-primary/40 transition-colors"
    } else {
        "w-full rounded-lg bg-foreground/[0.04] p-3 text-left hover:bg-foreground/[0.07] transition-colors"
    };
    let dot_class = match job.status {
        WorkflowStatus::Succeeded => "h-2 w-2 rounded-full bg-emerald-400",
        WorkflowStatus::Failed => "h-2 w-2 rounded-full bg-red-400",
        WorkflowStatus::Running => "h-2 w-2 rounded-full bg-sky-400 animate-pulse",
        WorkflowStatus::Canceled | WorkflowStatus::Skipped => "h-2 w-2 rounded-full bg-amber-400",
        WorkflowStatus::Idle | WorkflowStatus::Pending => "h-2 w-2 rounded-full bg-foreground/30",
    };

    rsx! {
        button {
            r#type: "button",
            class: "{card_class}",
            onclick: move |_| {
                let next = if selected { None } else { Some(job_id.clone()) };
                let _ = send(&WorkflowSelectJobRequest { job_id: next });
            },
            div { class: "flex items-center justify-between gap-2",
                div { class: "flex min-w-0 items-center gap-2",
                    span { class: "{dot_class}" }
                    span { class: "truncate text-xs font-semibold text-foreground", "{job.name}" }
                }
                if !job.needs.is_empty() {
                    Badge { class: "rounded bg-foreground/[0.06] px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground",
                        {job.needs.join(", ")}
                    }
                }
            }
            div { class: "mt-2 space-y-1",
                for step in job.steps.iter() {
                    div { class: "flex items-center justify-between gap-2 text-[11px]",
                        span { class: "truncate text-foreground/80", "{step.name}" }
                        if let Some(ms) = step.duration_ms {
                            span { class: "shrink-0 font-mono text-[10px] text-muted-foreground",
                                {format!("{:.1}s", ms as f64 / 1000.0)}
                            }
                        }
                    }
                }
            }
        }
    }
}

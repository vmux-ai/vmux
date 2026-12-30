use dioxus::prelude::*;
use vmux_api::session::{PlanItemSnapshot, PlanItemStatus, PlanSnapshot};
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};

#[component]
pub(super) fn SessionPlanSection(plan: PlanSnapshot) -> Element {
    let total = plan.items.len();
    let completed = plan
        .items
        .iter()
        .filter(|item| item.status == PlanItemStatus::Completed)
        .count();
    rsx! {
        section { class: "mb-5", aria_label: translate("agent-plan"),
            header { class: "mb-2 flex items-center justify-between gap-2 px-0.5",
                h3 { class: "text-[11px] font-medium uppercase tracking-[0.06em] text-muted-foreground",
                    {translate("agent-plan")}
                }
                span { class: "font-mono text-[10px] tabular-nums text-muted-foreground/80",
                    "{completed}/{total}"
                }
            }
            ol { class: "overflow-hidden rounded-lg border border-border/60 bg-card/45 divide-y divide-border/45",
                for item in plan.items {
                    SessionPlanRow { key: "{item.id}", item }
                }
            }
        }
    }
}

#[component]
fn SessionPlanRow(item: PlanItemSnapshot) -> Element {
    let text_class = match item.status {
        PlanItemStatus::Completed => "text-muted-foreground/65 line-through",
        PlanItemStatus::InProgress => "font-medium text-foreground",
        PlanItemStatus::Pending => "text-foreground/80",
        PlanItemStatus::Cancelled => "text-muted-foreground/50 line-through",
    };
    rsx! {
        li { class: "flex items-start gap-2.5 px-3 py-2 text-xs leading-snug",
            span { class: "mt-0.5 flex size-3.5 shrink-0 items-center justify-center",
                if item.status == PlanItemStatus::Completed {
                    LineIconView { icon: LineIcon::Check, class: "size-3 text-success".to_string() }
                } else if item.status == PlanItemStatus::InProgress {
                    span { class: "size-1.5 rounded-full bg-foreground animate-pulse" }
                } else if item.status == PlanItemStatus::Pending {
                    span { class: "size-2 rounded-full border border-muted-foreground/45" }
                } else {
                    LineIconView { icon: LineIcon::X, class: "size-3 text-muted-foreground/50".to_string() }
                }
            }
            span { class: "min-w-0 flex-1 break-words {text_class}", "{item.content}" }
        }
    }
}

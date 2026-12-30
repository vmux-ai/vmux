use dioxus::prelude::*;
use vmux_api::session::PlanSummary;
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};

#[component]
pub(super) fn DetailsToggle(
    details_available: bool,
    details_open: bool,
    #[props(default)] plan_summary: Option<PlanSummary>,
    on_details_toggle: EventHandler<()>,
) -> Element {
    let summary = (!details_open)
        .then_some(plan_summary)
        .flatten()
        .filter(|summary| summary.total > 0);
    let class = if summary.is_some() {
        "absolute right-3 top-2 z-50 inline-flex h-7 items-center gap-1.5 rounded-md border border-border/60 bg-card/90 px-2 text-[11px] font-medium text-foreground/85 backdrop-blur-sm transition-colors hover:border-foreground/25 hover:bg-card hover:text-foreground disabled:opacity-35"
    } else {
        "absolute right-3 top-2 z-50 flex size-7 items-center justify-center rounded-md bg-background/90 text-muted-foreground transition-colors hover:bg-card hover:text-foreground disabled:opacity-35"
    };
    rsx! {
        button {
            r#type: "button",
            class,
            title: translate("agent-details"),
            aria_label: translate("agent-details"),
            aria_expanded: details_open,
            disabled: !details_available,
            onclick: move |_| on_details_toggle.call(()),
            if let Some(summary) = summary {
                span { class: "text-muted-foreground", {translate("agent-plan")} }
                span { class: "font-mono text-[10px] tabular-nums text-foreground",
                    "{summary.completed}/{summary.total}"
                }
            }
            LineIconView { icon: LineIcon::Layout, class: "size-3.5 shrink-0" }
        }
    }
}

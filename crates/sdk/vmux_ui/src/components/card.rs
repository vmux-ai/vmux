use crate::cn::cn;
use crate::primitives::Attributes;
use dioxus::prelude::*;

#[derive(Clone, Copy, Default, PartialEq)]
pub enum CardVariant {
    #[default]
    Default,
    Panel,
}

impl CardVariant {
    fn classes(self) -> &'static str {
        match self {
            Self::Default => {
                "flex flex-col gap-6 rounded-xl border border-border bg-card py-6 text-foreground shadow-[0_1px_2px_rgba(0,0,0,0.025)]"
            }
            Self::Panel => {
                "flex min-h-0 flex-col overflow-hidden rounded-lg bg-foreground/[0.03] text-foreground transition-colors duration-150 hover:bg-foreground/[0.045]"
            }
        }
    }
}

#[component]
pub fn Card(
    #[props(default)] variant: CardVariant,
    onclick: Option<EventHandler<MouseEvent>>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let merged = Attributes::new()
        .class(cn([variant.classes()]))
        .attr("data-slot", "card")
        .merge(attributes);
    rsx! {
        div {
            onclick: move |event| _ = onclick.map(|callback| callback(event)),
            ..merged,
            {children}
        }
    }
}

#[component]
pub fn SectionCard(
    title: String,
    #[props(default)] count: Option<usize>,
    #[props(default)] description: Option<String>,
    #[props(default = rsx! {})] actions: Element,
    #[props(default)] class: String,
    #[props(default)] body_class: String,
    children: Element,
) -> Element {
    rsx! {
        section { class: cn(["flex flex-col gap-2", class.as_str()]),
            header { class: "flex items-center justify-between gap-2 px-1",
                div { class: "min-w-0 flex-1",
                    div { class: "flex items-center gap-2",
                        h2 { class: "truncate text-ui font-semibold text-foreground", "{title}" }
                        if let Some(count) = count {
                            span { class: "font-mono text-ui-xxs tabular-nums text-muted-foreground/70", "{count}" }
                        }
                    }
                    if let Some(description) = description {
                        p { class: "mt-0.5 text-ui-sm text-muted-foreground", "{description}" }
                    }
                }
                {actions}
            }
            div { class: cn(["divide-y divide-border rounded-xl border border-border/70 bg-card/55", body_class.as_str()]),
                {children}
            }
        }
    }
}

#[component]
pub fn CardHeader(
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let merged = Attributes::new()
        .class("grid auto-rows-min grid-rows-[auto_auto] items-start gap-2 px-6 [:has([data-slot=card-action])]:grid-cols-[1fr_auto]")
        .attr("data-slot", "card-header")
        .merge(attributes);
    rsx! {
        div { ..merged, {children} }
    }
}

#[component]
pub fn CardTitle(
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let merged = Attributes::new()
        .class("text-base font-semibold leading-none")
        .attr("data-slot", "card-title")
        .merge(attributes);
    rsx! {
        div { ..merged, {children} }
    }
}

#[component]
pub fn CardDescription(
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let merged = Attributes::new()
        .class("text-sm leading-5 text-muted-foreground")
        .attr("data-slot", "card-description")
        .merge(attributes);
    rsx! {
        div { ..merged, {children} }
    }
}

#[component]
pub fn CardContent(
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let merged = Attributes::new()
        .class("px-6")
        .attr("data-slot", "card-content")
        .merge(attributes);
    rsx! {
        div { ..merged, {children} }
    }
}

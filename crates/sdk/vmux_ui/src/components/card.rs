use crate::cn::cn;
use crate::primitives::Attributes;
use dioxus::prelude::*;

#[derive(Clone, Copy, Default, PartialEq)]
pub enum CardVariant {
    #[default]
    Default,
    Panel,
}

#[component]
pub fn Card(
    #[props(default)] variant: CardVariant,
    onclick: Option<EventHandler<MouseEvent>>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let variant_class = match variant {
        CardVariant::Default => {
            "flex flex-col gap-6 rounded-xl border border-border bg-card py-6 text-foreground shadow-[0_1px_2px_rgba(0,0,0,0.025)]"
        }
        CardVariant::Panel => {
            "flex min-h-0 flex-col overflow-hidden rounded-lg bg-surface-subtle text-foreground transition-colors duration-150 hover:bg-surface-subtle"
        }
    };
    let merged = Attributes::from([("class", cn([variant_class])), ("data-slot", "card".into())])
        + attributes;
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
            div { class: cn(["divide-y divide-border rounded-xl border border-border-subtle bg-card", body_class.as_str()]),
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
    let merged = Attributes::from([
        (
            "class",
            "grid auto-rows-min grid-rows-[auto_auto] items-start gap-2 px-6 [:has([data-slot=card-action])]:grid-cols-[1fr_auto]",
        ),
        ("data-slot", "card-header"),
    ]) + attributes;
    rsx! {
        div { ..merged, {children} }
    }
}

#[component]
pub fn CardTitle(
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let merged = Attributes::from([
        ("class", "text-base font-semibold leading-none"),
        ("data-slot", "card-title"),
    ]) + attributes;
    rsx! {
        div { ..merged, {children} }
    }
}

#[component]
pub fn CardDescription(
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let merged = Attributes::from([
        ("class", "text-sm leading-5 text-muted-foreground"),
        ("data-slot", "card-description"),
    ]) + attributes;
    rsx! {
        div { ..merged, {children} }
    }
}

#[component]
pub fn CardContent(
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let merged = Attributes::from([("class", "px-6"), ("data-slot", "card-content")]) + attributes;
    rsx! {
        div { ..merged, {children} }
    }
}

use crate::primitives::Attributes;
use dioxus::prelude::*;

#[component]
pub fn Badge(
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let merged = Attributes::new()
        .class("inline-flex shrink-0 items-center justify-center")
        .merge(attributes);
    rsx! {
        span { ..merged, {children} }
    }
}

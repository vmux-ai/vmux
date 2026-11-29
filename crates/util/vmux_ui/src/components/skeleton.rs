use crate::primitives::Attributes;
use dioxus::prelude::*;

#[component]
pub fn Skeleton(#[props(extends=GlobalAttributes)] attributes: Vec<Attribute>) -> Element {
    let merged = Attributes::new()
        .class("animate-pulse rounded-md bg-muted motion-reduce:animate-none")
        .merge(attributes);
    rsx! {
        div { ..merged }
    }
}

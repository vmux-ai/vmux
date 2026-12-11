use crate::primitives::Attributes;
use dioxus::prelude::*;

#[component]
pub fn Skeleton(#[props(extends=GlobalAttributes)] attributes: Vec<Attribute>) -> Element {
    let merged = Attributes::new()
        .class("vmux-skeleton rounded-md")
        .merge(attributes);
    rsx! {
        div { ..merged }
    }
}

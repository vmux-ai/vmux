use crate::primitives::Attributes;
use dioxus::prelude::*;

#[component]
pub fn Skeleton(#[props(extends=GlobalAttributes)] attributes: Vec<Attribute>) -> Element {
    let merged = Attributes::from(("class", "vmux-skeleton rounded-md")) + attributes;
    rsx! {
        div { ..merged }
    }
}

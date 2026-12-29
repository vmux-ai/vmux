use crate::components::button::IconButton;
use crate::icon::LineIcon;
use dioxus::prelude::*;

#[derive(Clone, Copy, PartialEq)]
pub struct PageBack(EventHandler<()>);

impl PageBack {
    pub fn new(on_back: EventHandler<()>) -> Self {
        Self(on_back)
    }
}

#[component]
pub fn BackButton() -> Element {
    let Some(back) = try_consume_context::<PageBack>() else {
        return rsx! {};
    };
    rsx! {
        IconButton {
            label: crate::i18n::translate("mobile-chat-back"),
            icon: LineIcon::ChevronLeft,
            onclick: move |_| back.0.call(()),
        }
    }
}

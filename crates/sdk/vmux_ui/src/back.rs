use crate::components::button::IconButton;
use crate::icon::LineIcon;
use dioxus::prelude::*;

#[derive(Clone, Copy, PartialEq)]
pub struct PageBack(EventHandler<()>);

impl PageBack {
    pub fn new(on_back: EventHandler<()>) -> Self {
        Self(on_back)
    }

    pub fn current() -> Option<Self> {
        try_consume_context::<Self>()
    }

    pub fn go(&self) {
        self.0.call(());
    }
}

#[component]
pub fn BackButton() -> Element {
    let Some(back) = PageBack::current() else {
        return rsx! {};
    };
    rsx! {
        IconButton {
            label: crate::i18n::translate("mobile-chat-back"),
            icon: LineIcon::ChevronLeft,
            onclick: move |_| back.go(),
        }
    }
}

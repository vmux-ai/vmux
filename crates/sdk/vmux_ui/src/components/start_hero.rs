use dioxus::prelude::*;

use crate::cn::cn;
use crate::i18n::translate;

pub const START_BACKDROP_CLASS: &str = "";

#[component]
pub fn StartBackdrop() -> Element {
    rsx! {}
}

#[component]
pub fn StartHero(
    #[props(default = true)] revealed: bool,
    #[props(default)] mark: Option<Element>,
    children: Element,
) -> Element {
    let reveal = if revealed {
        "opacity-100"
    } else {
        "opacity-0 blur-sm translate-y-4"
    };
    let class = cn([
        "relative z-10 mx-auto flex w-full max-w-md flex-col items-center gap-6 transition-all duration-700 ease-out motion-reduce:transition-none md:max-w-3xl md:gap-8",
        reveal,
    ]);

    rsx! {
        div { class,
            div { class: "flex flex-col items-center gap-2",
                if let Some(mark) = mark {
                    {mark}
                }
                h1 { class: "text-4xl font-semibold leading-none tracking-tight text-foreground sm:text-5xl md:text-6xl",
                    "vmux"
                }
                p { class: "text-sm text-muted-foreground md:text-base", {translate("start-tagline")} }
            }
            {children}
        }
    }
}

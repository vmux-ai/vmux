use dioxus::prelude::*;

#[derive(Clone, PartialEq, Eq)]
pub struct LightboxImage {
    pub src: String,
    pub alt: String,
}

pub fn provide_lightbox() -> Signal<Option<LightboxImage>> {
    let state = use_signal(|| Option::<LightboxImage>::None);
    use_context_provider(move || state)
}

#[component]
pub fn ExpandableImage(
    src: String,
    alt: String,
    #[props(default = "block h-full w-full object-cover".to_string())] class: String,
) -> Element {
    let lightbox = try_use_context::<Signal<Option<LightboxImage>>>();
    let click_src = src.clone();
    let click_alt = alt.clone();

    rsx! {
        button {
            r#type: "button",
            aria_label: "{alt}",
            class: "group/zoom relative block h-full w-full cursor-zoom-in border-0 bg-transparent p-0 text-left focus:outline-none focus-visible:ring-1 focus-visible:ring-text/50",
            onclick: move |event| {
                event.stop_propagation();
                if let Some(mut slot) = lightbox {
                    slot.set(Some(LightboxImage {
                        src: click_src.clone(),
                        alt: click_alt.clone(),
                    }));
                }
            },
            img {
                key: "{src}",
                src: "{src}",
                alt: "{alt}",
                width: "1568",
                height: "964",
                decoding: "async",
                class: "{class}",
            }
            span {
                aria_hidden: "true",
                class: "pointer-events-none absolute bottom-3 right-3 inline-flex h-8 w-8 items-center justify-center rounded-full border border-border bg-bg/85 text-text opacity-0 shadow-md backdrop-blur-md transition-opacity duration-150 group-hover/zoom:opacity-100 group-focus-visible/zoom:opacity-100",
                svg {
                    class: "h-4 w-4",
                    view_box: "0 0 24 24",
                    fill: "none",
                    stroke: "currentColor",
                    stroke_width: "1.9",
                    stroke_linecap: "round",
                    stroke_linejoin: "round",
                    polyline { points: "15 3 21 3 21 9" }
                    polyline { points: "9 21 3 21 3 15" }
                    line { x1: "21", y1: "3", x2: "14", y2: "10" }
                    line { x1: "3", y1: "21", x2: "10", y2: "14" }
                }
            }
        }
    }
}

#[component]
pub fn LightboxModal() -> Element {
    let Some(mut active) = try_use_context::<Signal<Option<LightboxImage>>>() else {
        return rsx! {};
    };
    crate::hooks::use_escape_key(move || {
        if active.peek().is_some() {
            active.set(None);
        }
    });
    let Some(image) = active() else {
        return rsx! {};
    };

    rsx! {
        div {
            role: "dialog",
            aria_modal: "true",
            aria_label: "{image.alt}",
            tabindex: "-1",
            class: "animate-panel-reveal fixed inset-0 z-50 flex cursor-zoom-out items-center justify-center bg-black/80 p-4 backdrop-blur-md sm:p-8",
            onclick: move |_| active.set(None),
            onkeydown: move |event| {
                if event.key() == Key::Escape {
                    active.set(None);
                }
            },
            button {
                r#type: "button",
                aria_label: "Close",
                class: "action-spring fixed right-4 top-4 z-10 inline-flex h-10 w-10 cursor-pointer items-center justify-center rounded-full border border-white/20 bg-black/60 text-white backdrop-blur-md hover:border-white/40 hover:bg-black/80 focus:outline-none focus-visible:ring-2 focus-visible:ring-white/60 active:scale-[0.95] sm:right-6 sm:top-6",
                onclick: move |event| {
                    event.stop_propagation();
                    active.set(None);
                },
                svg {
                    class: "h-5 w-5",
                    view_box: "0 0 24 24",
                    fill: "none",
                    stroke: "currentColor",
                    stroke_width: "2",
                    stroke_linecap: "round",
                    stroke_linejoin: "round",
                    "aria-hidden": "true",
                    line { x1: "18", y1: "6", x2: "6", y2: "18" }
                    line { x1: "6", y1: "6", x2: "18", y2: "18" }
                }
            }
            figure {
                class: "relative flex max-h-[92vh] max-w-[94vw] cursor-default flex-col items-center gap-3",
                onclick: move |event| event.stop_propagation(),
                img {
                    src: "{image.src}",
                    alt: "{image.alt}",
                    class: "max-h-[85vh] max-w-[94vw] rounded-xl border border-white/15 object-contain shadow-2xl",
                }
                if !image.alt.is_empty() {
                    figcaption { class: "max-w-3xl text-center text-xs text-white/80 sm:text-sm",
                        "{image.alt}"
                    }
                }
            }
        }
    }
}

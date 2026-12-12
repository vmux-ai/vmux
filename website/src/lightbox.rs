use dioxus::prelude::*;

use crate::i18n::t;
use crate::video_hooks::{current_time_of, seek_to, set_rate};

const LIGHTBOX_VIDEO_ID: &str = "lightbox-demo-video";

#[derive(Clone, PartialEq)]
pub enum LightboxMedia {
    Image {
        src: String,
        alt: String,
    },
    Video {
        src: String,
        poster: String,
        alt: String,
        start_time: f64,
        rate: f64,
    },
}

impl LightboxMedia {
    fn alt(&self) -> &str {
        match self {
            Self::Image { alt, .. } | Self::Video { alt, .. } => alt,
        }
    }
}

pub fn provide_lightbox() -> Signal<Option<LightboxMedia>> {
    let state = use_signal(|| Option::<LightboxMedia>::None);
    use_context_provider(move || state)
}

#[component]
pub fn ExpandIcon(#[props(default = "h-4 w-4".to_string())] class: String) -> Element {
    rsx! {
        svg {
            class: "{class}",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.9",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            polyline { points: "15 3 21 3 21 9" }
            polyline { points: "9 21 3 21 3 15" }
            line { x1: "21", y1: "3", x2: "14", y2: "10" }
            line { x1: "3", y1: "21", x2: "10", y2: "14" }
        }
    }
}

#[component]
pub fn ExpandableImage(
    src: String,
    alt: String,
    #[props(default = "block h-full w-full object-cover".to_string())] class: String,
) -> Element {
    let lightbox = try_use_context::<Signal<Option<LightboxMedia>>>();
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
                    slot.set(Some(LightboxMedia::Image {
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
                ExpandIcon {}
            }
        }
    }
}

#[component]
pub fn ExpandVideoButton(
    src: String,
    poster: String,
    alt: String,
    #[props(default)] video_id: Option<String>,
    #[props(default = 1.0)] rate: f64,
    #[props(default = false)] inline: bool,
) -> Element {
    let lightbox = try_use_context::<Signal<Option<LightboxMedia>>>();
    let label = t("ui-expand");
    let class = if inline {
        "pointer-events-auto inline-flex h-6 w-6 cursor-pointer items-center justify-center rounded-full text-text-muted hover:bg-text/[0.1] hover:text-text"
    } else {
        "pointer-events-auto absolute bottom-3 right-3 z-10 inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-full border border-border bg-bg/85 text-text opacity-0 shadow-md backdrop-blur-md transition-opacity duration-150 hover:bg-bg group-hover:opacity-100 group-focus-within:opacity-100 focus:opacity-100 focus:outline-none focus-visible:ring-1 focus-visible:ring-text/50"
    };
    let icon_class = if inline {
        "h-3 w-3".to_string()
    } else {
        "h-4 w-4".to_string()
    };

    rsx! {
        button {
            r#type: "button",
            aria_label: "{label}",
            title: "{label}",
            class: "{class}",
            onclick: move |event| {
                event.stop_propagation();
                if let Some(mut slot) = lightbox {
                    let start_time = video_id
                        .as_deref()
                        .map(current_time_of)
                        .unwrap_or(0.0);
                    slot.set(Some(LightboxMedia::Video {
                        src: src.clone(),
                        poster: poster.clone(),
                        alt: alt.clone(),
                        start_time,
                        rate,
                    }));
                }
            },
            ExpandIcon { class: icon_class }
        }
    }
}

#[component]
pub fn LightboxModal() -> Element {
    let Some(mut active) = try_use_context::<Signal<Option<LightboxMedia>>>() else {
        return rsx! {};
    };
    crate::hooks::use_escape_key(move || {
        if active.peek().is_some() {
            active.set(None);
        }
    });
    let media = active();
    let video_sync = match &media {
        Some(LightboxMedia::Video {
            src,
            start_time,
            rate,
            ..
        }) => Some((src.clone(), *start_time, *rate)),
        _ => None,
    };
    use_effect(use_reactive!(|video_sync| {
        if let Some((_, start_time, rate)) = video_sync {
            if start_time > 0.05 {
                seek_to(LIGHTBOX_VIDEO_ID, start_time, true);
            }
            if (rate - 1.0).abs() > 0.01 {
                set_rate(LIGHTBOX_VIDEO_ID, rate);
            }
        }
    }));

    let Some(media) = media else {
        return rsx! {};
    };
    let alt = media.alt().to_string();

    rsx! {
        div {
            role: "dialog",
            aria_modal: "true",
            aria_label: "{alt}",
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
                match media {
                    LightboxMedia::Image { src, alt } => rsx! {
                        img {
                            src: "{src}",
                            alt: "{alt}",
                            class: "max-h-[85vh] max-w-[94vw] rounded-xl border border-white/15 object-contain shadow-2xl",
                        }
                    },
                    LightboxMedia::Video {
                        src,
                        poster,
                        alt,
                        ..
                    } => rsx! {
                        video {
                            key: "{src}",
                            id: "{LIGHTBOX_VIDEO_ID}",
                            src: "{src}",
                            poster: "{poster}",
                            autoplay: true,
                            muted: true,
                            r#loop: true,
                            playsinline: true,
                            controls: true,
                            preload: "metadata",
                            aria_label: "{alt}",
                            class: "max-h-[85vh] max-w-[94vw] rounded-xl border border-white/15 bg-black object-contain shadow-2xl",
                        }
                    },
                }
                if !alt.is_empty() {
                    figcaption { class: "max-w-3xl text-center text-xs text-white/80 sm:text-sm",
                        "{alt}"
                    }
                }
            }
        }
    }
}

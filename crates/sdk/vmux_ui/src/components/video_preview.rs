use dioxus::prelude::*;

use crate::cn::cn;
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};

#[component]
pub fn DemoVideoPreview(
    video_url: String,
    poster_url: String,
    title: String,
    #[props(default)] caption: String,
    #[props(default)] class: String,
) -> Element {
    let mut playing = use_signal(|| true);
    let mut failed = use_signal(|| false);
    let mut poster_failed = use_signal(|| false);
    let url_for_reset = video_url.clone();
    use_effect(use_reactive!(|url_for_reset| {
        let _ = url_for_reset;
        failed.set(false);
        poster_failed.set(false);
    }));
    let has_video = !failed() && !video_url.is_empty();
    let show_video = playing() && has_video;
    let show_poster = !poster_failed() && !poster_url.is_empty();
    if !has_video && !show_poster {
        return rsx! {};
    }
    let toggle_label = if playing() {
        translate("inspector-trace-pause")
    } else {
        translate("agent-video-play")
    };

    rsx! {
        figure {
            "data-slot": "demo-video-preview",
            class: cn([
                "overflow-hidden rounded-xl border border-border-subtle bg-card",
                class.as_str(),
            ]),
            div { class: "relative aspect-[16/10] w-full overflow-hidden bg-surface-subtle",
                if show_video {
                    video {
                        class: "h-full w-full object-cover motion-reduce:hidden",
                        src: "{video_url}",
                        poster: "{poster_url}",
                        autoplay: true,
                        r#loop: true,
                        muted: true,
                        playsinline: true,
                        preload: "metadata",
                        aria_label: "{title}",
                        onerror: move |_| failed.set(true),
                    }
                    if !poster_url.is_empty() {
                        img {
                            class: "hidden h-full w-full object-cover motion-reduce:block",
                            src: "{poster_url}",
                            alt: "{title}",
                            draggable: "false",
                        }
                    }
                } else if show_poster {
                    img {
                        class: "h-full w-full object-cover",
                        src: "{poster_url}",
                        alt: "{title}",
                        draggable: "false",
                        onerror: move |_| poster_failed.set(true),
                    }
                }
                if !failed() && !video_url.is_empty() {
                    button {
                        r#type: "button",
                        title: toggle_label.clone(),
                        aria_label: toggle_label,
                        aria_pressed: (!playing()).then_some("true"),
                        class: "absolute bottom-2.5 right-2.5 inline-flex size-7 cursor-pointer items-center justify-center rounded-full border border-border-subtle bg-background/85 text-foreground shadow-sm backdrop-blur-md transition-colors hover:bg-background focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/40 motion-reduce:hidden",
                        onclick: move |_| playing.set(!playing()),
                        LineIconView {
                            icon: if playing() { LineIcon::Square } else { LineIcon::Play },
                            class: "size-3".to_string(),
                        }
                    }
                }
            }
            if !caption.is_empty() {
                figcaption { class: "flex items-center justify-between gap-2 border-t border-border-subtle px-3.5 py-2 text-xs text-muted-foreground",
                    span { class: "truncate", "{caption}" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[component]
    fn PreviewDemo() -> Element {
        rsx! {
            DemoVideoPreview {
                video_url: "https://example.com/demo.mp4".to_string(),
                poster_url: "https://example.com/demo.jpg".to_string(),
                title: "Appearance".to_string(),
                caption: "Switch between Light, Dark, and 6 presets.".to_string(),
            }
        }
    }

    #[test]
    fn demo_video_preview_reserves_aspect_geometry_and_renders_muted_loop_with_poster_fallback() {
        let mut dom = VirtualDom::new(PreviewDemo);
        dom.rebuild_in_place();
        dom.render_immediate_to_vec();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("aspect-[16/10]"), "{html}");
        assert!(html.contains("<video"), "{html}");
        assert!(
            html.contains("poster=\"https://example.com/demo.jpg\""),
            "{html}"
        );
        assert!(html.contains("motion-reduce:hidden"), "{html}");
        assert!(html.contains("motion-reduce:block"), "{html}");
        assert!(
            html.contains("Switch between Light, Dark, and 6 presets."),
            "{html}"
        );
    }
}

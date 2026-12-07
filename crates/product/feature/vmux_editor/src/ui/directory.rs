use dioxus::prelude::*;
use vmux_ecs::event::{FilePreviewItem, PreviewKind};
use vmux_ui::i18n::translate;
use vmux_ui::media::MediaElement;

use super::text_style::StyledSpanStyle;

pub(super) struct PreviewDom;

impl PreviewDom {
    const VIDEO_HOST_ID: &str = "vmux-video-host";

    pub(super) fn toggle_video() {
        MediaElement::with_id("preview-video").toggle_playback();
    }

    fn format_size(bytes: u64) -> String {
        let kb = 1024.0;
        let mb = kb * 1024.0;
        let gb = mb * 1024.0;
        let b = bytes as f64;
        if b >= gb {
            format!("{:.1} GB", b / gb)
        } else if b >= mb {
            format!("{:.1} MB", b / mb)
        } else if b >= kb {
            format!("{:.1} KB", b / kb)
        } else {
            format!("{bytes} B")
        }
    }
}

#[component]
pub(super) fn PreviewPane(preview: Option<FilePreviewItem>) -> Element {
    let Some(preview) = preview else {
        return rsx! { div { class: "text-xs text-muted-foreground opacity-60", "" } };
    };
    match &preview.kind {
        PreviewKind::Dir(_) => rsx! {
            div { class: "text-xs text-muted-foreground opacity-60", "" }
        },
        PreviewKind::Image { url } => rsx! {
            img { src: "{url}", class: "max-h-full max-w-full rounded-xl object-contain shadow-[0_0_30px_-8px_color-mix(in_oklab,var(--primary)_40%,transparent)] ring-1 ring-primary/20" }
        },
        PreviewKind::Video { url, path, native } => {
            if *native {
                let path = path.clone();
                rsx! {
                    div {
                        key: "{path}",
                        id: PreviewDom::VIDEO_HOST_ID,
                        class: "h-full w-full rounded-xl bg-background/70 ring-1 ring-primary/20",
                    }
                }
            } else {
                rsx! {
                    video {
                        id: "preview-video",
                        src: "{url}",
                        controls: true,
                        autoplay: false,
                        class: "max-h-full max-w-full rounded-xl shadow-[0_0_30px_-8px_color-mix(in_oklab,var(--primary)_40%,transparent)] ring-1 ring-primary/20",
                    }
                }
            }
        }
        PreviewKind::Text(lines) => rsx! {
            div { class: "h-full w-full overflow-auto font-mono text-xs leading-snug",
                for line in lines.iter() {
                    div { key: "{line.line_no}", class: "whitespace-pre",
                        for (index, span) in line.spans.iter().enumerate() {
                            span { key: "{index}", style: "{StyledSpanStyle::of(span)}", "{span.text}" }
                        }
                    }
                }
            }
        },
        PreviewKind::Info {
            size,
            modified,
            kind,
        } => rsx! {
            div { class: "space-y-1 text-center text-xs text-muted-foreground",
                div {
                    class: "uppercase tracking-wide text-foreground/80",
                    {match kind.as_str() {
                        "image (too large to preview)" => translate("editor-preview-large-image"),
                        "binary" => translate("editor-preview-binary"),
                        "file" => translate("editor-preview-file"),
                        _ => kind.clone(),
                    }}
                }
                div { "{PreviewDom::format_size(*size)}" }
                if !modified.is_empty() {
                    div { class: "opacity-70", "{modified}" }
                }
            }
        },
        PreviewKind::Error(message) => rsx! {
            div { class: "text-xs text-destructive", "{message}" }
        },
    }
}

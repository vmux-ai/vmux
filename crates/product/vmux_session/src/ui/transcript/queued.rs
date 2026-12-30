use super::super::item::UserAttachment;
use super::super::state::Chat;
use crate::event::{ChatCancelQueuedPrompt, ChatClearQueue, ChatResume};
use dioxus::prelude::*;
use vmux_api::prompt_media::ChatAttachment;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};

#[component]
pub(super) fn QueuedAttachments(attachments: Vec<ChatAttachment>) -> Element {
    let mut thumbs = Vec::new();
    let mut plain = Vec::new();
    let mut videos = Vec::new();
    for attachment in attachments {
        if attachment.mime_type.starts_with("video/") && !attachment.media_url.is_empty() {
            videos.push(attachment);
            continue;
        }
        match attachment.preview_data_url.is_empty() {
            true => plain.push(attachment.name),
            false => thumbs.push((
                attachment.path,
                attachment.name,
                attachment.preview_data_url,
            )),
        }
    }
    rsx! {
        if !videos.is_empty() {
            div { class: "mt-1 flex flex-wrap gap-2",
                for attachment in videos {
                    UserAttachment { key: "q-video-{attachment.path}", attachment, onload: move |_| {} }
                }
            }
        }
        if !thumbs.is_empty() {
            div { class: "mt-1 flex flex-wrap gap-1.5",
                for (path , name , preview) in thumbs {
                    img {
                        key: "q-thumb-{path}",
                        src: "{preview}",
                        alt: "{name}",
                        title: "{name}",
                        loading: "lazy",
                        decoding: "async",
                        class: "h-16 w-auto max-w-48 rounded-lg object-cover",
                    }
                }
            }
        }
        if !plain.is_empty() {
            span { class: "block text-xs text-foreground/45",
                {format!("{} {}", translate("agent-attached"), plain.join(", "))}
            }
        }
    }
}

#[component]
pub(in super::super) fn QueuedPrompts(chat: Chat) -> Element {
    let (mut queued, paused) = {
        let snapshot = chat.snapshot.value.read();
        (snapshot.queued.clone(), snapshot.paused)
    };
    let has_setup_prompt = ((chat.setup_pending)() || (chat.setup_busy)())
        && chat.root.read().transcript.items.is_empty()
        && !queued.is_empty();
    if has_setup_prompt {
        queued.remove(0);
    }
    if queued.is_empty() {
        return rsx! {};
    }
    let count = queued.len();
    rsx! {
        div { class: "flex flex-col items-end gap-1.5",
            for queued_prompt in queued.into_iter() {
                div {
                    key: "q{queued_prompt.id}",
                    class: "group flex max-w-[80%] items-center gap-2 border-l-2 border-dashed border-foreground/20 py-2 pl-3 pr-2 text-sm text-muted-foreground",
                    span { class: "shrink-0 text-[10px] uppercase tracking-wide text-foreground/40", {translate("agent-queued")} }
                    span { class: "min-w-0 flex-1 whitespace-pre-wrap break-words",
                        if !queued_prompt.text.is_empty() {
                            "{queued_prompt.text}"
                        }
                        if !queued_prompt.attachments.is_empty() {
                            QueuedAttachments {
                                attachments: queued_prompt.attachments.clone(),
                            }
                        }
                    }
                    button {
                        class: "flex shrink-0 items-center rounded-lg p-1 text-foreground/35 opacity-70 transition hover:bg-foreground/10 hover:text-foreground hover:opacity-100 focus:opacity-100",
                        title: translate("agent-cancel-queued"),
                        onclick: move |_| {
                            let _ = send(&ChatCancelQueuedPrompt { id: queued_prompt.id });
                        },
                        LineIconView { icon: LineIcon::X, class: "h-3.5 w-3.5".to_string() }
                    }
                }
            }
            if paused {
                div { class: "flex items-center gap-1",
                    button {
                        class: "flex items-center gap-1 rounded-lg px-2 py-1 text-xs text-muted-foreground transition hover:bg-foreground/10 hover:text-foreground",
                        title: translate("agent-resume-queued"),
                        onclick: move |_| {
                            let _ = send(&ChatResume);
                        },
                        svg {
                            class: "h-3.5 w-3.5",
                            view_box: "0 0 24 24",
                            fill: "currentColor",
                            path { d: "M8 5v14l11-7z" }
                        }
                        span { class: "tabular-nums", "{count}" }
                    }
                    button {
                        class: "flex items-center rounded-lg p-1 text-muted-foreground transition hover:bg-foreground/10 hover:text-foreground",
                        title: translate("agent-clear-queue"),
                        onclick: move |_| {
                            let _ = send(&ChatClearQueue);
                        },
                        LineIconView { icon: LineIcon::X, class: "h-3.5 w-3.5".to_string() }
                    }
                }
            }
            div { class: "flex items-center gap-2 pr-1 text-[10px] text-foreground/40",
                vmux_ui::components::composer::ShortcutHint { shortcut: "Esc", label: translate("agent-send-all-now") }
            }
        }
    }
}

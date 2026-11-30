use dioxus::prelude::*;
use vmux_api::chat::ChatItem;
use vmux_api::prompt_media::ChatAttachment;
use vmux_ui::clipboard::Clipboard;
use vmux_ui::components::avatar::{AgentThumbnail, Avatar};
use vmux_ui::file_icon::FilePath;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView};

use tool::ToolFileLink;
pub(super) use tool::ToolFileMenu;
use turn::DisclosureIcon;
pub use turn::TurnView;

mod block;
mod subagent;
#[cfg(test)]
mod tests;
mod tool;
mod turn;

#[component]
pub fn UserBubble(
    avatar_name: String,
    avatar_color: String,
    #[props(default)] copy_text: String,
    #[props(default)] created_at_ms: u64,
    #[props(default)] compact: bool,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let presentation = if compact {
        ""
    } else {
        "chat-message-enter [contain-intrinsic-size:auto_160px] [contain:layout_paint_style] [content-visibility:auto]"
    };
    let padding = if compact { "py-2" } else { "py-3" };
    rsx! {
        div { class: "{presentation} chat-user-bubble group flex w-full flex-row-reverse items-start justify-start gap-3 px-1 py-1 text-sm", "data-vmux-scroll-layout": (!compact).then_some(""), ..attributes,
            Avatar {
                src: None,
                seed: avatar_name.clone(),
                background: avatar_color,
                alt: avatar_name.clone(),
                class: "mt-1 h-6 w-6 text-[8px]".to_string(),
            }
            div { class: "relative min-w-0 max-w-[80%] flex-none",
                div { class: "flex min-w-0 flex-col gap-2 rounded-2xl bg-foreground/[0.045] px-4 {padding} text-left", {children} }
                if !compact { MessageMeta { text: copy_text, created_at_ms, right: true } }
            }
        }
    }
}

#[component]
pub fn AssistantTurn(
    agent_id: String,
    name: String,
    avatar_src: Option<String>,
    avatar_background: String,
    #[props(default)] copy_text: String,
    #[props(default)] created_at_ms: u64,
    #[props(default)] compact: bool,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let presentation = if compact {
        ""
    } else {
        "chat-message-enter [contain-intrinsic-size:auto_160px] [contain:layout_paint_style] [content-visibility:auto]"
    };
    rsx! {
        div { class: "{presentation} chat-assistant-turn group flex w-full gap-3 px-1 py-1", "data-vmux-scroll-layout": (!compact).then_some(""), ..attributes,
            AgentThumbnail {
                src: avatar_src,
                seed: agent_id,
                background: avatar_background,
                alt: name.clone(),
                class: "mt-0.5 h-6 w-6 text-[8px]".to_string(),
            }
            div { class: "relative min-w-0 flex-1",
                if !compact { div { class: "mb-1 text-xs font-medium text-muted-foreground", "{name}" } }
                div { class: "flex min-w-0 flex-col gap-2.5", {children} }
                if !compact { MessageMeta { text: copy_text, created_at_ms } }
            }
        }
    }
}

#[component]
fn MessageMeta(text: String, created_at_ms: u64, #[props(default)] right: bool) -> Element {
    let alignment = if right {
        "justify-end"
    } else {
        "justify-start"
    };
    let timestamp = message_timestamp(created_at_ms);
    rsx! {
        div { class: "mt-1 flex h-6 items-center gap-1 {alignment} text-[11px] text-muted-foreground/45",
            if let Some(timestamp) = timestamp {
                span { class: "pointer-events-none tabular-nums opacity-0 transition-opacity group-hover:opacity-100", "{timestamp}" }
            }
            if !text.is_empty() {
                MessageCopyButton { text }
            }
        }
    }
}

fn message_timestamp(created_at_ms: u64) -> Option<String> {
    if created_at_ms == 0 {
        return None;
    }
    let timestamp = i64::try_from(created_at_ms).ok()?;
    let utc = chrono::DateTime::<chrono::Utc>::from_timestamp_millis(timestamp)?;
    Some(
        utc.with_timezone(&chrono::Local)
            .format("%H:%M")
            .to_string(),
    )
}

#[component]
pub fn MessageCopyButton(text: String) -> Element {
    let label = translate("agent-copy");
    rsx! {
        button {
            class: "pointer-events-none flex h-6 w-6 items-center justify-center rounded-md text-muted-foreground/60 opacity-0 transition group-hover:pointer-events-auto group-hover:opacity-100 hover:bg-foreground/[0.08] hover:text-foreground focus-visible:pointer-events-auto focus-visible:opacity-100",
            title: "{label}",
            aria_label: "{label}",
            onclick: move |event| {
                event.stop_propagation();
                Clipboard::write(&text);
            },
            LineIconView { icon: LineIcon::Copy, class: "h-3.5 w-3.5" }
        }
    }
}

#[component]
pub fn ChatItemRow(
    absolute_index: usize,
    item: ChatItem,
    agent_id: String,
    agent_name: String,
    agent_avatar: Option<String>,
    agent_color: String,
    user_name: String,
    user_color: String,
    on_media_load: EventHandler<()>,
    #[props(default)] latest: bool,
) -> Element {
    let key = absolute_index;
    let item = &item;
    match item {
        ChatItem::User {
            text,
            context,
            attachments,
            created_at_ms,
            ..
        } => {
            let mut attachments = attachments.clone();
            vmux_api::prompt_media::PromptMediaPaths::append_videos(text, &mut attachments);
            rsx! {
            UserBubble {
                avatar_name: user_name,
                avatar_color: user_color,
                copy_text: text.clone(),
                created_at_ms: *created_at_ms,
                if let Some(context) = context {
                    details { class: "disclosure user-context-panel rounded-xl border",
                        summary { class: "flex cursor-pointer select-none items-center gap-2 px-2.5 py-2 text-xs list-none [&::-webkit-details-marker]:hidden",
                            DisclosureIcon {}
                            span { class: "flex h-5 w-5 shrink-0 items-center justify-center text-muted-foreground/75",
                                LineIconView { icon: LineIcon::Shield, class: "h-3 w-3" }
                            }
                            span { class: "font-medium", {translate("agent-prompt-context")} }
                            span {
                                class: "text-[10px] text-muted-foreground",
                                {translate_with(
                                    "agent-bytes",
                                    &[("count", TranslationValue::Number(context.len() as i64))],
                                )}
                            }
                        }
                        pre { class: "user-context-content max-h-72 overflow-auto whitespace-pre-wrap rounded-lg px-3 py-2.5 font-mono text-[11px] leading-relaxed text-muted-foreground", "{context}" }
                    }
                }
                if !text.is_empty() {
                    div { class: "whitespace-pre-wrap break-words", "{text}" }
                }
                if !attachments.is_empty() {
                    div { class: "flex w-full flex-col gap-2",
                        for attachment in attachments {
                            UserAttachment {
                                attachment: attachment.clone(),
                                onload: on_media_load,
                            }
                        }
                    }
                }
            }
            }
        }
        ChatItem::Turn(turn) => rsx! {
            TurnView {
                turn_index: key,
                turn: turn.clone(),
                agent_id,
                agent_name,
                agent_avatar,
                agent_color,
                latest,
            }
        },
    }
}

#[component]
pub(super) fn UserAttachment(attachment: ChatAttachment, onload: EventHandler<()>) -> Element {
    let mut playing = use_signal(|| false);
    let mut started = use_signal(|| false);
    let mut failed = use_signal(|| false);
    let media_id = use_hook(|| format!("chat-video-{}", uuid::Uuid::new_v4()));
    if attachment.mime_type.starts_with("video/") && !failed() {
        let play_id = media_id.clone();
        return rsx! {
            figure {
                key: "message-attachment-{attachment.path}",
                class: "w-96 max-w-full min-w-0 overflow-hidden rounded-xl bg-background/50",
                div { class: "relative aspect-video w-full",
                    video {
                        id: media_id,
                        src: (!attachment.media_url.is_empty()).then(|| format!("{}#t=0.001", attachment.media_url)),
                        preload: "metadata",
                        playsinline: true,
                        controls: started(),
                        class: "h-full w-full object-contain",
                        onloadeddata: move |_| onload.call(()),
                        onplay: move |_| { started.set(true); playing.set(true); },
                        onpause: move |_| playing.set(false),
                        onended: move |_| playing.set(false),
                        onerror: move |_| { failed.set(true); onload.call(()); },
                    }
                    if !playing() {
                        button {
                            r#type: "button",
                            class: "absolute inset-0 flex cursor-pointer items-center justify-center bg-black/10",
                            aria_label: translate("agent-video-play"),
                            disabled: attachment.media_url.is_empty(),
                            onclick: move |_| vmux_ui::media::MediaElement::with_id(&play_id).toggle_playback(),
                            span { class: "flex size-12 items-center justify-center rounded-full bg-black/60 text-white backdrop-blur-sm transition-transform hover:scale-105 motion-reduce:transition-none",
                                svg { class: "size-6", view_box: "0 0 24 24", fill: "currentColor", "aria-hidden": "true",
                                    path { d: "M8 5v14l11-7z" }
                                }
                            }
                        }
                    }
                }
                figcaption { class: "truncate px-3 py-2 text-xs text-muted-foreground", ToolFileLink { path: attachment.path.clone() } }
            }
        };
    }
    let preview_data_url = &attachment.preview_data_url;
    if attachment.mime_type.starts_with("image/") && !preview_data_url.is_empty() {
        return rsx! {
            figure {
                key: "message-attachment-{attachment.path}",
                class: "w-full overflow-hidden rounded-xl",
                title: "{attachment.name}",
                img {
                    src: "{preview_data_url}",
                    alt: "{attachment.name}",
                    loading: "lazy",
                    decoding: "async",
                    class: "max-h-80 w-full object-cover",
                    onload: move |_| onload.call(()),
                }
            }
        };
    }
    rsx! {
        div {
            key: "message-attachment-{attachment.path}",
            class: "flex min-w-32 max-w-64 items-center gap-2 rounded-xl bg-foreground/[0.06] px-3 py-2 ring-1 ring-inset ring-foreground/10",
            span { class: "font-mono text-[10px] font-semibold tracking-wide text-muted-foreground", "{FilePath(&attachment.name).extension_label()}" }
            span { class: "truncate text-xs text-muted-foreground", ToolFileLink { path: attachment.path.clone() } }
        }
    }
}

pub const MD_CSS: &str = include_str!("markdown.css");

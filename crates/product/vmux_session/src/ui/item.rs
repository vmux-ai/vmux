use dioxus::prelude::*;
use vmux_api::chat::ChatItem;
use vmux_api::command_bar::OpenRequest;
use vmux_api::open_target::{OpenTarget, PaneDirection, PaneOpenMode, PaneTarget};
use vmux_api::prompt_media::{ChatAttachment, PromptMediaPaths, PromptVideoAppend};
use vmux_ecs::time::{CivilDateTime, EpochMillis, HourMinute, Local};
use vmux_markdown::{RichLinkLabel, TextUrlParts};
use vmux_ui::components::avatar::{Avatar, ProviderThumbnail};
use vmux_ui::components::context_menu::ContextMenuTrigger;
use vmux_ui::components::copy::CopyButton;
use vmux_ui::components::message::MessageFrame;
use vmux_ui::favicon::Favicon;
use vmux_ui::file_icon::FilePath;
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView};
use vmux_ui::media::MediaElement;
use vmux_ui::navigation::NavigationGesture;
use vmux_ui::transport::HostEffect;

pub(super) use tool::ToolFileMenu;
use tool::{FileMenu, ToolFileLink};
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
    #[props(default)] edit_action: Option<EventHandler<()>>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let presentation = if compact {
        ""
    } else {
        "[contain-intrinsic-size:auto_160px] [contain:layout_paint_style] [content-visibility:auto]"
    };
    let padding = if compact { "py-1.5" } else { "py-2.5" };
    rsx! {
        div { class: "{presentation} chat-user-bubble group flex w-full flex-row-reverse items-start justify-start gap-2.5 px-1 py-0.5 text-sm", "data-vmux-scroll-layout": (!compact).then_some(""), ..attributes,
            Avatar {
                src: None,
                seed: avatar_name.clone(),
                background: avatar_color,
                alt: avatar_name.clone(),
                class: "mt-1 h-6 w-6 text-[8px]".to_string(),
            }
            div { class: "relative min-w-0 max-w-[80%] flex-none",
                div { class: "flex min-w-0 flex-col gap-2 rounded-2xl bg-card px-4 {padding} text-left shadow-xs ring-1 ring-inset ring-border-subtle", {children} }
                if !compact { MessageMeta { text: copy_text, created_at_ms, right: true, edit_action } }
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
    #[props(default)] retry_action: Option<EventHandler<()>>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    rsx! {
        MessageFrame {
            name: name.clone(), compact, reserve_metadata: false, attributes,
            avatar: Some(rsx! { ProviderThumbnail {
                src: avatar_src, seed: agent_id, background: avatar_background,
                alt: name.clone(), class: "mt-0.5 h-6 w-6 text-[8px]".to_string(),
            } }),
            metadata: (!compact).then(|| rsx! { MessageMeta { text: copy_text, created_at_ms, retry_action } }),
            {children}
        }
    }
}

#[component]
fn MessageMeta(
    text: String,
    created_at_ms: u64,
    #[props(default)] right: bool,
    #[props(default)] edit_action: Option<EventHandler<()>>,
    #[props(default)] retry_action: Option<EventHandler<()>>,
) -> Element {
    let alignment = if right {
        "right-0 justify-end"
    } else {
        "left-0 justify-start"
    };
    let timestamp = Option::<String>::from(MessageTimestamp(created_at_ms));
    if timestamp.is_none() && text.is_empty() && edit_action.is_none() && retry_action.is_none() {
        return rsx! {};
    }
    let edit_label = translate("agent-edit-prompt");
    let retry_label = translate("common-retry");
    rsx! {
        div { class: "pointer-events-none absolute -bottom-5 z-10 flex h-5 items-center gap-1 {alignment} text-[11px] text-muted-foreground opacity-0 transition-opacity group-hover:pointer-events-auto group-hover:opacity-100 group-focus-within:pointer-events-auto group-focus-within:opacity-100",
            if let Some(timestamp) = timestamp {
                span { class: "pointer-events-none tabular-nums", "{timestamp}" }
            }
            if let Some(edit_action) = edit_action {
                button {
                    r#type: "button",
                    class: "flex h-5 w-5 cursor-pointer items-center justify-center rounded text-muted-foreground transition-colors hover:bg-foreground/[0.08] hover:text-foreground",
                    title: "{edit_label}",
                    aria_label: "{edit_label}",
                    onclick: move |event: MouseEvent| {
                        event.stop_propagation();
                        edit_action.call(());
                    },
                    LineIconView { icon: LineIcon::Pencil, class: "h-3 w-3".to_string() }
                }
            }
            if let Some(retry_action) = retry_action {
                button {
                    r#type: "button",
                    class: "flex h-5 w-5 cursor-pointer items-center justify-center rounded text-muted-foreground transition-colors hover:bg-foreground/[0.08] hover:text-foreground",
                    title: "{retry_label}",
                    aria_label: "{retry_label}",
                    onclick: move |event: MouseEvent| {
                        event.stop_propagation();
                        retry_action.call(());
                    },
                    LineIconView { icon: LineIcon::RotateCcw, class: "h-3 w-3".to_string() }
                }
            }
            if !text.is_empty() {
                MessageCopyButton { text }
            }
        }
    }
}

#[derive(Clone, Copy)]
struct MessageTimestamp(u64);

impl From<MessageTimestamp> for Option<String> {
    fn from(timestamp: MessageTimestamp) -> Self {
        if timestamp.0 == 0 {
            return None;
        }
        let timestamp = i64::try_from(timestamp.0).ok()?;
        let local = CivilDateTime::try_from(Local(EpochMillis(timestamp))).ok()?;
        Some(HourMinute(local).to_string())
    }
}

#[component]
pub fn MessageCopyButton(text: String) -> Element {
    rsx! {
        CopyButton {
            text,
            label: translate("agent-copy"),
            class: "pointer-events-none opacity-0 group-hover:pointer-events-auto group-hover:opacity-100 focus-visible:pointer-events-auto focus-visible:opacity-100".to_string(),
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
    #[props(default)] edit_action: Option<EventHandler<()>>,
    #[props(default)] retry_action: Option<EventHandler<()>>,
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
            let () = PromptVideoAppend(PromptMediaPaths(text), &mut attachments).into();
            rsx! {
            UserBubble {
                avatar_name: user_name,
                avatar_color: user_color,
                copy_text: text.clone(),
                created_at_ms: *created_at_ms,
                edit_action,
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
                    UserMessageText { text: text.clone() }
                }
                if !attachments.is_empty() {
                    div { class: "flex w-full flex-col gap-2",
                        for attachment in attachments {
                            UserAttachment {
                                key: "message-attachment-{attachment.path}",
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
                retry_action,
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
                            onclick: move |_| {
                                let _ = bool::from(HostEffect::from(MediaElement {
                                    element_id: play_id.clone(),
                                }));
                            },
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
            class: "flex min-w-32 max-w-64 items-center gap-2 rounded-xl bg-card px-3 py-2 shadow-xs ring-1 ring-inset ring-border",
            span { class: "font-mono text-[10px] font-semibold tracking-wide text-muted-foreground", "{String::from(FilePath(&attachment.name))}" }
            span { class: "truncate text-xs text-muted-foreground", ToolFileLink { path: attachment.path.clone() } }
        }
    }
}

#[component]
fn UserMessageText(text: String) -> Element {
    let segments: Vec<(bool, String)> = Vec::from(TextUrlParts {
        text: &text,
        app_scheme: "vmux",
    })
    .into_iter()
    .map(|(is_url, part)| (is_url, part.to_string()))
    .collect();
    rsx! {
        div { class: "whitespace-pre-wrap break-words",
            for (index, (is_url, part)) in segments.into_iter().enumerate() {
                if is_url {
                    RichUrlChip { key: "url-{index}", url: part }
                } else {
                    span { key: "txt-{index}", "{part}" }
                }
            }
        }
    }
}

#[component]
fn RichUrlChip(url: String) -> Element {
    let menu = try_consume_context::<FileMenu>();
    let label = String::try_from(RichLinkLabel {
        url: &url,
        app_scheme: "vmux",
    })
    .unwrap_or_else(|()| url.clone());
    let clicked_url = url.clone();
    let context_url = url.clone();
    let chip = rsx! {
        a {
            href: "{url}",
            title: "{url}",
            class: "chat-url-chip",
            onclick: move |event: MouseEvent| {
                event.prevent_default();
                event.stop_propagation();
                let gesture = OpenTarget::from(NavigationGesture::from(&event));
                let target = if gesture == OpenTarget::InPlace {
                    OpenTarget::InPane {
                        direction: PaneDirection::Right,
                        target: PaneTarget::Existing,
                        mode: PaneOpenMode::NewStack,
                    }
                } else {
                    gesture
                };
                let _ = send(&OpenRequest {
                    value: clicked_url.clone(),
                    open: Some(target),
                });
            },
            oncontextmenu: move |_| {
                if let Some(mut menu) = menu {
                    menu.0.set(context_url.clone());
                }
            },
            Favicon {
                favicon_url: String::new(),
                url: url.clone(),
                class: Some("chat-url-favicon".to_string()),
                globe_class: Some("chat-url-favicon text-muted-foreground".to_string()),
                app_scheme: Some("vmux".to_string()),
            }
            span { class: "chat-url-label", "{label}" }
        }
    };
    if menu.is_some() {
        rsx! { ContextMenuTrigger { {chip} } }
    } else {
        chip
    }
}

pub const MD_CSS: &str = include_str!("markdown.css");

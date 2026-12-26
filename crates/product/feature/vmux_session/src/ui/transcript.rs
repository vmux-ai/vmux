use super::conversation::{Keys, Turn};
use super::state::Chat;
use crate::{Failure, FailureKind};
use dioxus::prelude::*;
use jump_rail::{TurnAnchor, TurnJumpRail};
use queued::QueuedAttachments;
pub(super) use queued::QueuedPrompts;
use std::{cell::RefCell, rc::Rc};
use virtual_list::{TRANSCRIPT_TURN_HEIGHT, TranscriptTurnList};
use vmux_ui::components::skeleton::Skeleton;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView};

mod jump_rail;
mod queued;
mod virtual_list;

#[component]
fn SetupReplies(chat: Chat) -> Element {
    let state = vmux_ui::hooks::use_ui_state::<crate::onboarding::OnboardingUiState>()
        .state
        .read()
        .clone();
    let visible_count = if state.session_id == chat.transcript.session_id() {
        state.replies.len()
    } else {
        0
    };
    use_effect(use_reactive!(|(visible_count, chat)| {
        if visible_count > 0 && (chat.transcript.at_bottom)() {
            chat.transcript.follow();
        }
    }));
    if state.session_id != chat.transcript.session_id() {
        return rsx! {};
    }
    rsx! {
        for (index, reply) in state.replies.into_iter().enumerate() {
            SetupReplyTurn { key: "setup-reply-{index}", chat, reply }
        }
    }
}

#[component]
fn SetupReplyTurn(chat: Chat, reply: crate::onboarding::SetupReply) -> Element {
    let question = translate(if reply.label_key.is_empty() {
        "onboarding-agent-question"
    } else {
        "onboarding-connection-choice"
    });
    let text = if reply.label_key.is_empty() {
        reply.value
    } else {
        translate(&reply.label_key)
    };
    rsx! {
        super::setup::Turn { agent_name: chat.header_name(),
            p { class: "text-sm leading-relaxed", "{question}" }
        }
        super::item::UserBubble { avatar_name: chat.user.name(), avatar_color: chat.user.color(), copy_text: text.clone(),
            "{text}"
        }
    }
}

#[component]
pub(super) fn ChatTranscript(
    chat: Chat,
    #[props(default)] reserve_details_toggle: bool,
) -> Element {
    use_hook(vmux_ui::scroll::StickySections::install);
    let section_keys = use_hook(|| Rc::new(RefCell::new(Keys::default())));
    let mut scroll_container = chat.transcript.scroll_container;
    let at_bottom = chat.transcript.at_bottom;
    let transcript = chat.transcript.current();
    let setup = chat.setup_pending();
    let transcript_loading = !setup
        && (!chat.transcript.ready() || (chat.status() != "errored" && chat.transcript_loading()));
    let generation = transcript.generation;
    let prepend_revision = transcript.prepend_revision;
    let loaded_start = transcript.loaded_start;
    let history_loading = transcript.loading;
    let has_older = transcript.has_older;
    let items = transcript.items;
    let initial_scroll = chat.transcript.initial_scroll();
    let placement_pending = !transcript_loading && !items.is_empty() && initial_scroll.is_empty();
    let latest_index = loaded_start as usize + items.len().saturating_sub(1);
    let mut turns = Turn::group(items, loaded_start as usize);
    let setup_prompt = chat.setup_prompt();
    let user_name = chat.user.name();
    let user_color = chat.user.color();
    section_keys.borrow_mut().assign(&mut turns);
    let turn_anchors: Vec<TurnAnchor> = turns
        .iter()
        .enumerate()
        .filter_map(|(turn_index, turn)| {
            let excerpt = turn.prompt()?;
            let label = excerpt.label();
            (!label.is_empty()).then_some(TurnAnchor {
                turn_index,
                target: excerpt.target,
                label,
            })
        })
        .collect();
    let has_turns = !transcript_loading && !turns.is_empty();
    let awaiting_first_reply =
        has_turns && chat.streaming() && turns.last().is_some_and(|turn| turn.awaiting_assistant());
    let show_error_reply = !setup && chat.status() == "errored" && !chat.run.error().is_empty();
    let header_el = (has_turns && (loaded_start > 0 || has_older)).then(|| {
        rsx! { HistorySentinel { loading: history_loading } }
    });
    let footer_el = has_turns.then(|| {
        rsx! {
            if awaiting_first_reply {
                StreamingThinkingSkeleton {
                    agent_name: chat.header_name(),
                }
            }
            if show_error_reply {
                ErrorReply {
                    agent_name: chat.header_name(),
                    error: chat.run.error(),
                }
            }
            div {
                id: "chat-bottom",
                class: "h-px shrink-0",
                onmounted: move |_| {
                    if *at_bottom.peek() {
                        chat.transcript.follow();
                    }
                },
            }
            if chat.queue.paused() {
                div { class: "flex items-center gap-3 py-1 text-xs text-muted-foreground",
                    span { class: "h-px flex-1 bg-foreground/10" }
                    span { class: "shrink-0", {translate("agent-interrupted")} }
                    span { class: "h-px flex-1 bg-foreground/10" }
                }
            }
        }
    });
    rsx! {
        if !transcript_loading && turn_anchors.len() >= 2 {
            TurnJumpRail {
                anchors: turn_anchors,
                on_jump: move |(turn_index, target): (usize, String)| {
                    chat.transcript.reveal(&target);
                    vmux_ui::scroll::ScrollIntoView::element_to_smooth(
                        "chat-transcript-virtual-list",
                        turn_index as f64 * TRANSCRIPT_TURN_HEIGHT,
                    );
                },
            }
        }
        super::surface::Transcript {
            initial_scroll,
            placement_pending,
            at_bottom: at_bottom(),
            filled: transcript_loading,
            busy: chat.in_use(),
            reserve_details_toggle,
            virtualized: has_turns,
            on_mounted: move |e: MountedEvent| {
                scroll_container.set(Some(e.data()));
                if *at_bottom.peek() {
                    chat.transcript.follow();
                }
            },
            on_keydown: move |event: KeyboardEvent| {
                if matches!(event.key(), Key::ArrowUp | Key::PageUp | Key::Home) {
                    chat.transcript.note_scroll_input();
                }
            },
            on_wheel: move |event: WheelEvent| {
                if event.delta().strip_units().y < 0.0 {
                    chat.transcript.scroll_input();
                } else {
                    chat.transcript.note_scroll_input();
                }
            },
            on_touchmove: move |_| chat.transcript.scroll_input(),
            on_scroll: move |event: ScrollEvent| chat.transcript.scrolled(&event),
            on_scrollend: move |event: ScrollEvent| chat.transcript.scrolled(&event),
            on_resize: move |_| {
                if *chat.transcript.initial_follow.peek() || *at_bottom.peek() { chat.transcript.follow(); }
            },
                if setup { super::setup::ConnectedWelcome { chat } }
                if transcript_loading {
                    TranscriptSkeleton {}
                } else if !has_turns && (loaded_start > 0 || has_older) {
                    HistorySentinel { loading: history_loading }
                }
                if !transcript_loading {
                    if let Some(prompt) = setup_prompt {
                        super::item::UserBubble { avatar_name: user_name.clone(), avatar_color: user_color.clone(), copy_text: prompt.text.clone(),
                            "{prompt.text}"
                            QueuedAttachments { attachments: prompt.attachments }
                        }
                    }
                }
                SetupReplies { chat }
                if !transcript_loading && chat.status() == "authentication" {
                    super::authentication::Authentication { chat }
                } else if !transcript_loading && chat.status() == "errored" && setup {
                    super::setup::Turn { p { class: "text-sm leading-relaxed", {translate("onboarding-setup-failed")} } }
                } else if !transcript_loading && setup && chat.setup_busy() {
                    InstallIntro { chat, detail: chat.install_detail() }
                } else if !transcript_loading && !setup && chat.status() == "preparing" {
                    StreamingThinkingSkeleton {
                        agent_name: chat.header_name(),
                    }
                } else if !transcript_loading && turns.is_empty() && chat.status() == "idle" {
                    ReadyIntro { chat }
                }
                if has_turns {
                    TranscriptTurnList {
                        turns,
                        latest_index,
                        chat,
                        generation,
                        prepend_revision,
                        loaded_start,
                        has_older,
                        history_loading,
                        at_bottom: at_bottom(),
                        jump_target: None,
                        header: header_el,
                        footer: footer_el,
                    }
                } else {
                    if show_error_reply && !transcript_loading {
                        ErrorReply {
                            agent_name: chat.header_name(),
                            error: chat.run.error(),
                        }
                    }
                    div {
                        id: "chat-bottom",
                        class: "h-px shrink-0",
                        onmounted: move |_| {
                            if *at_bottom.peek() {
                                chat.transcript.follow();
                            }
                        },
                    }
                    if chat.queue.paused() {
                        div { class: "flex items-center gap-3 py-1 text-xs text-muted-foreground",
                            span { class: "h-px flex-1 bg-foreground/10" }
                            span { class: "shrink-0", {translate("agent-interrupted")} }
                            span { class: "h-px flex-1 bg-foreground/10" }
                        }
                    }
                }
        }
    }
}

#[component]
fn HistorySentinel(loading: bool) -> Element {
    rsx! {
        div { class: "flex h-8 shrink-0 items-center justify-center",
            if loading {
                div { class: "flex w-28 flex-col gap-1.5",
                    Skeleton { class: "h-1.5 w-full bg-foreground/[0.07]" }
                    Skeleton { class: "h-1.5 w-3/4 bg-foreground/[0.05]" }
                }
            }
        }
    }
}

#[component]
fn StreamingThinkingSkeleton(agent_name: String) -> Element {
    rsx! {
        div {
            class: "flex w-3/4 max-w-xl items-start gap-3 px-1 py-2",
            "data-vmux-thinking-skeleton": "",
            aria_busy: true,
            Skeleton { class: "size-6 shrink-0 rounded-full bg-foreground/[0.08]" }
            div { class: "flex min-w-0 flex-1 flex-col gap-2 pt-0.5",
                span { class: "text-xs font-medium text-muted-foreground", "{agent_name}" }
                Skeleton { class: "h-2.5 w-full bg-foreground/[0.08]" }
                Skeleton { class: "h-2.5 w-4/5 bg-foreground/[0.06]" }
                Skeleton { class: "h-2.5 w-2/5 bg-foreground/[0.05]" }
            }
        }
    }
}

#[component]
pub(super) fn TranscriptSkeleton() -> Element {
    rsx! {
        div { class: "flex min-h-full shrink-0 flex-col justify-end gap-5 px-1 py-1", "data-vmux-loading-surface": "",
            div { class: "ml-auto flex w-2/3 items-start justify-end gap-3",
                div { class: "flex min-w-0 flex-1 flex-col items-end gap-2 pt-1",
                    Skeleton { class: "h-2.5 w-12 bg-foreground/[0.07]" }
                    Skeleton { class: "h-3 w-40 bg-foreground/[0.08]" }
                }
                Skeleton { class: "size-6 shrink-0 rounded-full bg-foreground/[0.08]" }
            }
            div { class: "flex w-3/4 items-start gap-3",
                Skeleton { class: "size-6 shrink-0 rounded-full bg-foreground/[0.08]" }
                div { class: "flex min-w-0 flex-1 flex-col gap-2 pt-1",
                    Skeleton { class: "h-2.5 w-14 bg-foreground/[0.07]" }
                    Skeleton { class: "h-3 w-full bg-foreground/[0.08]" }
                    Skeleton { class: "h-3 w-4/5 bg-foreground/[0.07]" }
                    Skeleton { class: "h-3 w-3/5 bg-foreground/[0.06]" }
                }
            }
            div { class: "ml-auto flex w-1/2 items-start justify-end gap-3",
                div { class: "flex min-w-0 flex-1 flex-col items-end gap-2 pt-1",
                    Skeleton { class: "h-2.5 w-12 bg-foreground/[0.07]" }
                    Skeleton { class: "h-3 w-32 bg-foreground/[0.08]" }
                }
                Skeleton { class: "size-6 shrink-0 rounded-full bg-foreground/[0.08]" }
            }
        }
    }
}

#[component]
fn InstallIntro(chat: Chat, detail: String) -> Element {
    let phase = if chat.installing() || chat.installing_splash() || chat.status() == "installing" {
        super::setup::Phase::Installation
    } else {
        super::setup::Phase::Preparation
    };
    rsx! {
        super::setup::ProgressTurn { phase, agent_name: chat.header_name(), detail, percent: chat.install_percent() }
    }
}

#[component]
fn ReadyIntro(chat: Chat) -> Element {
    rsx! {
        super::setup::Turn { agent_name: chat.header_name(),
            p { class: "text-sm leading-relaxed",
                {translate_with("onboarding-ready", &[("agent", TranslationValue::String(&chat.header_name()))])}
            }
        }
    }
}

#[component]
pub(super) fn HandoffDivider(source: String, truncated: bool) -> Element {
    rsx! {
        div { class: "flex items-center gap-2 py-1 text-xs text-muted-foreground",
            span { class: "h-px flex-1 bg-foreground/10" }
            span {
                {translate_with(
                    "agent-continued-from",
                    &[("source", TranslationValue::String(&source))],
                )}
            }
            if truncated {
                span { class: "text-warning/80", {format!("· {}", translate("agent-older-context-omitted"))} }
            }
            span { class: "h-px flex-1 bg-foreground/10" }
        }
    }
}

#[component]
fn ErrorReply(agent_name: String, error: String) -> Element {
    let failure = Failure(&error);
    let summary = failure
        .provider_message()
        .unwrap_or_else(|| match failure.kind() {
            FailureKind::Busy => translate("sessions-busy-detail"),
            FailureKind::MissingHistory => translate("sessions-history-unavailable"),
            FailureKind::Connection => translate("sessions-connection-interrupted"),
            FailureKind::Setup => translate("onboarding-setup-failed"),
            FailureKind::Other => translate("sessions-operation-failed"),
        });
    rsx! {
        div { class: "flex items-start gap-2.5 rounded-xl border border-destructive/25 bg-destructive/[0.06] px-3.5 py-2.5 text-sm text-foreground",
            LineIconView {
                icon: LineIcon::AlertCircle,
                class: "mt-0.5 size-4 shrink-0 text-destructive".to_string(),
            }
            div { class: "min-w-0 flex-1",
                if !agent_name.is_empty() {
                    p { class: "text-xs font-medium text-muted-foreground", "{agent_name}" }
                }
                p { class: "mt-0.5 break-words text-sm leading-relaxed text-foreground", "{summary}" }
            }
        }
    }
}

#[cfg(test)]
mod tests;

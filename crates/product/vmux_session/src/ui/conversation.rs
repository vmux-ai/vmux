use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use dioxus::prelude::*;
use std::collections::HashMap;
use vmux_api::chat::ChatItem;
use vmux_markdown::HtmlRenderer;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

use crate::event::ChatSubmit;

use super::format::ImportedMessages;
use super::item::{ChatItemRow, UserBubble};
use super::state::Chat;
use super::transcript::HandoffDivider;

#[component]
pub(super) fn Section(
    turn: Turn,
    latest_index: usize,
    #[props(default)] latest_turn: bool,
    chat: Chat,
) -> Element {
    let prompt = turn.prompt();
    let prompt_text = prompt.as_ref().map(|excerpt| excerpt.text.clone());
    let has_header = prompt.is_some();
    let start = turn.start;
    let turn_key = turn.key();
    let (
        handoff_source,
        handoff_truncated,
        handoff_count,
        icon,
        agent,
        agent_name,
        agent_color,
        user_name,
        user_color,
    ) = {
        let snapshot = chat.snapshot.value.read();
        let user_name = if snapshot.user_name.is_empty() {
            translate("team-you")
        } else {
            snapshot.user_name.clone()
        };
        let user_color = if snapshot.user_color.is_empty() {
            "#3b82f6".to_string()
        } else {
            snapshot.user_color.clone()
        };
        (
            snapshot.handoff_source.clone(),
            snapshot.handoff_truncated,
            snapshot.handoff_message_count,
            snapshot.agent_icon.clone(),
            snapshot.agent_id.clone(),
            snapshot.header_name.clone(),
            snapshot.accent_color.clone(),
            user_name,
            user_color,
        )
    };
    let agent_avatar = (!icon.is_empty()).then_some(icon);
    rsx! {
        section {
            class: "relative",
            "data-vmux-sticky-section": "",
            "data-vmux-latest-turn": latest_turn.then_some(turn_key),
            div { class: "pointer-events-none absolute inset-x-0 top-0 h-px", "data-vmux-sticky-sentinel": "", aria_hidden: true }
            if has_header {
                header { class: "pointer-events-none sticky top-0 z-30 h-12", "data-vmux-sticky-header": "", inert: true, aria_hidden: true,
                    div { class: "flex h-12 flex-col justify-center bg-[linear-gradient(to_bottom,var(--background)_0%,color-mix(in_srgb,var(--background)_90%,transparent)_75%,transparent_100%)] pb-3 pt-1", "data-vmux-sticky-content": "",
                        if let Some(excerpt) = prompt {
                            PinnedMessage {
                                excerpt,
                                chat,
                                label: translate("session-turn-view-prompt"),
                                name: user_name.clone(),
                                color: user_color.clone(),
                            }
                        }
                    }
                }
            }
            div { class: if has_header { "-mt-12 flex flex-col gap-3" } else { "flex flex-col gap-3" },
                for (offset, item) in turn.items.into_iter().enumerate() {
                    {
                        let index = start + offset;
                        let item_key = turn.item_keys.get(offset).cloned().unwrap_or_else(|| index.to_string());
                        let item_id = if item_key.parse::<usize>().is_ok() {
                            format!("chat-item-{item_key}")
                        } else {
                            format!("chat-item-{}", URL_SAFE_NO_PAD.encode(&item_key))
                        };
                        let user_anchor = matches!(&item, ChatItem::User { .. });
                        let edit_action: Option<EventHandler<()>> = match &item {
                            ChatItem::User { text, .. } if !text.trim().is_empty() && !(chat.in_use)() => {
                                let draft_text = text.clone();
                                Some(EventHandler::new(move |()| {
                                    chat.edit_draft.call(draft_text.clone());
                                }))
                            }
                            _ => None,
                        };
                        let retry_action: Option<EventHandler<()>> = match &item {
                            ChatItem::Turn(turn_data) if !turn_data.running && !(chat.in_use)() => {
                                prompt_text.clone().map(|retry_text| {
                                    EventHandler::new(move |()| {
                                        let text = retry_text.trim().to_string();
                                        if !text.is_empty()
                                            && !(chat.in_use)()
                                            && send(&ChatSubmit { text }).is_ok()
                                        {
                                            let mut at_bottom = chat.transcript.at_bottom;
                                            at_bottom.set(true);
                                        }
                                    })
                                })
                            }
                            _ => None,
                        };
                        rsx! {
                            div {
                                key: "{item_key}",
                                id: "{item_id}",
                                "data-vmux-scroll-anchor": user_anchor.then_some(""),
                                ChatItemRow {
                                    absolute_index: index,
                                    item,
                                    agent_id: agent.clone(),
                                    agent_name: agent_name.clone(),
                                    agent_avatar: agent_avatar.clone(),
                                    agent_color: agent_color.clone(),
                                    user_name: user_name.clone(),
                                    user_color: user_color.clone(),
                                    edit_action,
                                    retry_action,
                                    latest: index == latest_index,
                                    on_media_load: move |_| {
                                        if *chat.transcript.at_bottom.peek() {
                                            chat.transcript.follow.call(());
                                        }
                                    },
                                }
                            }
                            if !handoff_source.is_empty() && ImportedMessages::new(handoff_count).boundary(index) {
                                HandoffDivider { source: handoff_source.clone(), truncated: handoff_truncated }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn PinnedMessage(
    excerpt: Excerpt,
    chat: Chat,
    label: String,
    name: String,
    color: String,
) -> Element {
    let text = excerpt.label();
    let target = excerpt.target;
    rsx! {
        UserBubble { avatar_name: name, avatar_color: color, compact: true,
            button {
                r#type: "button",
                class: "block min-w-0 truncate text-left text-sm leading-5 text-foreground/90",
                aria_label: label,
                title: excerpt.text,
                onclick: move |_| chat.transcript.reveal.call(target.clone()),
                "{text}"
            }
        }
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct Turn {
    key: String,
    start: usize,
    items: Vec<ChatItem>,
    item_keys: Vec<String>,
}

impl Turn {
    pub(super) fn group(items: Vec<ChatItem>, loaded_start: usize) -> Vec<Self> {
        let mut turns: Vec<Self> = Vec::new();
        for (offset, item) in items.into_iter().enumerate() {
            if matches!(item, ChatItem::User { .. }) || turns.is_empty() {
                turns.push(Self {
                    key: (loaded_start + offset).to_string(),
                    start: loaded_start + offset,
                    items: vec![item],
                    item_keys: Vec::new(),
                });
            } else if let Some(turn) = turns.last_mut() {
                turn.items.push(item);
            }
        }
        turns
    }

    pub(super) fn key(&self) -> String {
        self.key.clone()
    }

    pub(super) fn awaiting_assistant(&self) -> bool {
        self.items
            .iter()
            .any(|item| matches!(item, ChatItem::User { .. }))
            && !self.items.iter().any(|item| match item {
                ChatItem::User { .. } => false,
                ChatItem::Turn(turn) => !turn.rows.is_empty(),
            })
    }

    pub(super) fn prompt(&self) -> Option<Excerpt> {
        for (offset, item) in self.items.iter().enumerate() {
            let ChatItem::User {
                text, attachments, ..
            } = item
            else {
                continue;
            };
            let text = if text.trim().is_empty() {
                let mut names = Vec::new();
                for attachment in attachments {
                    names.push(attachment.name.as_str());
                }
                names.join(", ")
            } else {
                text.clone()
            };
            if !text.is_empty() {
                let key = self
                    .item_keys
                    .get(offset)
                    .cloned()
                    .unwrap_or_else(|| (self.start + offset).to_string());
                let target = if key.parse::<usize>().is_ok() {
                    format!("chat-item-{key}")
                } else {
                    format!("chat-item-{}", URL_SAFE_NO_PAD.encode(&key))
                };
                return Some(Excerpt { target, text });
            }
        }
        None
    }
}

#[derive(Default)]
pub(super) struct Keys {
    sections: HashMap<String, String>,
    items: HashMap<String, String>,
}

impl Keys {
    pub(super) fn assign(&mut self, turns: &mut [Turn]) {
        let mut next_sections = HashMap::new();
        let mut next_items = HashMap::new();
        for turn in turns {
            let mut section_ids = Vec::new();
            turn.item_keys.clear();
            let turn_anchor = turn.items.first().and_then(|item| match item {
                ChatItem::User { event_id, .. } if !event_id.is_empty() => Some(event_id.clone()),
                _ => None,
            });
            for (offset, item) in turn.items.iter().enumerate() {
                let mut ids = item.identity_keys();
                if matches!(item, ChatItem::Turn(_))
                    && let Some(anchor) = &turn_anchor
                {
                    ids.insert(0, format!("{anchor}:turn:{offset}"));
                }
                if ids.is_empty() {
                    ids.push((turn.start + offset).to_string());
                }
                let key = ids
                    .iter()
                    .find_map(|id| self.items.get(id))
                    .cloned()
                    .unwrap_or_else(|| ids[0].clone());
                for id in &ids {
                    next_items.insert(id.clone(), key.clone());
                }
                turn.item_keys.push(key);
                section_ids.extend(ids);
            }
            turn.key = section_ids
                .iter()
                .find_map(|id| self.sections.get(id))
                .cloned()
                .unwrap_or_else(|| section_ids[0].clone());
            for id in section_ids {
                next_sections.insert(id, turn.key.clone());
            }
        }
        self.sections = next_sections;
        self.items = next_items;
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct Excerpt {
    pub(super) target: String,
    pub(super) text: String,
}

impl Excerpt {
    pub(super) fn label(&self) -> String {
        for line in self.text.lines() {
            if line.trim().is_empty() {
                continue;
            }
            let label = String::from(HtmlRenderer {
                source: line.trim(),
                previous: None,
                plain_text: true,
            });
            if !label.is_empty() {
                return label;
            }
        }
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_api::chat::{ChatTurn, ChatTurnRow};
    use vmux_api::prompt_media::ChatAttachment;

    #[test]
    fn same_turn_prefix_preserves_existing_section_and_message_keys() {
        let mut keys = Keys::default();
        let mut initial = Turn::group(
            vec![ChatItem::Turn(ChatTurn {
                block_ids: vec!["existing-response".into()],
                ..Default::default()
            })],
            0,
        );
        keys.assign(&mut initial);
        let section = initial[0].key();
        let item = initial[0].item_keys[0].clone();
        let mut expanded = Turn::group(
            vec![
                ChatItem::User {
                    event_id: "first-prompt".into(),
                    text: "First prompt".into(),
                    context: None,
                    attachments: Vec::new(),
                    created_at_ms: 0,
                },
                ChatItem::Turn(ChatTurn {
                    block_ids: vec!["older-response".into(), "existing-response".into()],
                    ..Default::default()
                }),
            ],
            0,
        );
        keys.assign(&mut expanded);
        assert_eq!(expanded[0].key(), section);
        assert_eq!(expanded[0].item_keys[1], item);
        assert_ne!(expanded[0].item_keys[0], item);
        assert_eq!(
            expanded[0].prompt().unwrap().target,
            format!("chat-item-{}", URL_SAFE_NO_PAD.encode("first-prompt"))
        );
    }

    #[test]
    fn sticky_prompts_keep_their_own_message_targets_across_turns() {
        let turns = Turn::group(
            vec![
                ChatItem::user("First request"),
                ChatItem::Turn(ChatTurn {
                    rows: vec![
                        ChatTurnRow::Text {
                            index: 1,
                            text: "Initial response".into(),
                        },
                        ChatTurnRow::Text {
                            index: 4,
                            text: "## Final **answer**\n\nMore detail".into(),
                        },
                    ],
                    ..Default::default()
                }),
                ChatItem::user("Second request"),
                ChatItem::Turn(ChatTurn {
                    rows: vec![ChatTurnRow::Text {
                        index: 2,
                        text: "Another answer".into(),
                    }],
                    ..Default::default()
                }),
            ],
            8,
        );
        assert_eq!(turns.len(), 2);
        assert_eq!(turns[0].prompt().unwrap().label(), "First request");
        assert_eq!(turns[0].prompt().unwrap().target, "chat-item-8");
        assert_eq!(turns[1].prompt().unwrap().target, "chat-item-10");
        assert_eq!(turns[1].prompt().unwrap().label(), "Second request");
    }

    #[test]
    fn sticky_history_without_a_loaded_prompt_does_not_borrow_the_next_prompts_text() {
        let turns = Turn::group(
            vec![
                ChatItem::Turn(ChatTurn {
                    rows: vec![ChatTurnRow::Text {
                        index: 3,
                        text: "Earlier answer".into(),
                    }],
                    ..Default::default()
                }),
                ChatItem::user("Next request"),
                ChatItem::Turn(ChatTurn {
                    rows: vec![ChatTurnRow::Text {
                        index: 1,
                        text: "Next answer".into(),
                    }],
                    ..Default::default()
                }),
            ],
            24,
        );
        assert!(turns[0].prompt().is_none());
        assert_eq!(turns[1].prompt().unwrap().target, "chat-item-25");
    }

    #[test]
    fn sticky_prompts_show_attachment_names_when_the_message_has_no_text() {
        let turns = Turn::group(
            vec![ChatItem::User {
                event_id: String::new(),
                text: String::new(),
                context: None,
                created_at_ms: 0,
                attachments: vec![ChatAttachment {
                    name: "recording.mov".into(),
                    ..Default::default()
                }],
            }],
            0,
        );
        assert_eq!(turns[0].prompt().unwrap().label(), "recording.mov");
    }

    #[test]
    fn sticky_history_prepends_keep_existing_sections_and_messages_mounted() {
        let item = ChatItem::Turn(ChatTurn {
            rows: vec![ChatTurnRow::Text {
                index: 0,
                text: "Existing response".into(),
            }],
            ..Default::default()
        });
        let mut keys = Keys::default();
        let mut original = Turn::group(vec![item.clone()], 24);
        keys.assign(&mut original);
        let key = original[0].key();
        let mut expanded = Turn::group(vec![ChatItem::user("Earlier prompt"), item], 23);
        keys.assign(&mut expanded);
        assert_eq!(expanded[0].key(), key);
        assert_eq!(expanded[0].prompt().unwrap().target, "chat-item-23");
    }

    #[test]
    fn turn_awaits_assistant_only_before_first_reply_block() {
        let waiting = Turn::group(vec![ChatItem::user("Compare flights")], 0);
        assert!(waiting[0].awaiting_assistant());

        let answered = Turn::group(
            vec![
                ChatItem::user("Compare flights"),
                ChatItem::Turn(ChatTurn {
                    rows: vec![ChatTurnRow::Text {
                        index: 0,
                        text: "Checking fares".into(),
                    }],
                    ..Default::default()
                }),
            ],
            0,
        );
        assert!(!answered[0].awaiting_assistant());
    }
}

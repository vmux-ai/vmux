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
    let prompt = Excerpt::try_from(&turn).ok();
    let prompt_text = prompt.as_ref().map(|excerpt| excerpt.text.clone());
    let has_header = prompt.is_some();
    let start = turn.start;
    let turn_key = turn.key.clone();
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
                            if !handoff_source.is_empty()
                                && bool::from(ImportedMessages {
                                    count: handoff_count,
                                    index,
                                })
                            {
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
    let text = String::from(&excerpt);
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
    pub(super) key: String,
    start: usize,
    items: Vec<ChatItem>,
    item_keys: Vec<String>,
}

pub(super) struct GroupedTurns {
    pub(super) items: Vec<ChatItem>,
    pub(super) loaded_start: usize,
}

impl From<GroupedTurns> for Vec<Turn> {
    fn from(input: GroupedTurns) -> Self {
        let mut turns: Self = Self::new();
        for (offset, item) in input.items.into_iter().enumerate() {
            if matches!(item, ChatItem::User { .. }) || turns.is_empty() {
                turns.push(Turn {
                    key: (input.loaded_start + offset).to_string(),
                    start: input.loaded_start + offset,
                    items: vec![item],
                    item_keys: Vec::new(),
                });
            } else if let Some(turn) = turns.last_mut() {
                turn.items.push(item);
            }
        }
        turns
    }
}

impl From<&Turn> for bool {
    fn from(turn: &Turn) -> Self {
        turn.items
            .iter()
            .any(|item| matches!(item, ChatItem::User { .. }))
            && !turn.items.iter().any(|item| match item {
                ChatItem::User { .. } => false,
                ChatItem::Turn(turn) => !turn.rows.is_empty(),
            })
    }
}

impl TryFrom<&Turn> for Excerpt {
    type Error = ();

    fn try_from(turn: &Turn) -> Result<Self, Self::Error> {
        for (offset, item) in turn.items.iter().enumerate() {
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
                let key = turn
                    .item_keys
                    .get(offset)
                    .cloned()
                    .unwrap_or_else(|| (turn.start + offset).to_string());
                let target = if key.parse::<usize>().is_ok() {
                    format!("chat-item-{key}")
                } else {
                    format!("chat-item-{}", URL_SAFE_NO_PAD.encode(&key))
                };
                return Ok(Self { target, text });
            }
        }
        Err(())
    }
}

#[derive(Default)]
pub(super) struct Keys {
    sections: HashMap<String, String>,
    items: HashMap<String, String>,
}

pub(super) struct AssignedTurns<'a> {
    pub(super) keys: &'a mut Keys,
    pub(super) turns: &'a mut [Turn],
}

impl From<AssignedTurns<'_>> for () {
    fn from(input: AssignedTurns<'_>) {
        let mut next_sections = HashMap::new();
        let mut next_items = HashMap::new();
        for turn in input.turns {
            let mut section_ids = Vec::new();
            turn.item_keys.clear();
            let turn_anchor = turn.items.first().and_then(|item| match item {
                ChatItem::User { event_id, .. } if !event_id.is_empty() => Some(event_id.clone()),
                _ => None,
            });
            for (offset, item) in turn.items.iter().enumerate() {
                let mut ids = Vec::<String>::from(item);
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
                    .find_map(|id| input.keys.items.get(id))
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
                .find_map(|id| input.keys.sections.get(id))
                .cloned()
                .unwrap_or_else(|| section_ids[0].clone());
            for id in section_ids {
                next_sections.insert(id, turn.key.clone());
            }
        }
        input.keys.sections = next_sections;
        input.keys.items = next_items;
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct Excerpt {
    pub(super) target: String,
    pub(super) text: String,
}

impl From<&Excerpt> for String {
    fn from(excerpt: &Excerpt) -> Self {
        for line in excerpt.text.lines() {
            if line.trim().is_empty() {
                continue;
            }
            let label = Self::from(HtmlRenderer {
                source: line.trim(),
                previous: None,
                plain_text: true,
            });
            if !label.is_empty() {
                return label;
            }
        }
        Self::new()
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
        let mut initial = Vec::from(GroupedTurns {
            items: vec![ChatItem::Turn(ChatTurn {
                block_ids: vec!["existing-response".into()],
                ..Default::default()
            })],
            loaded_start: 0,
        });
        let () = AssignedTurns {
            keys: &mut keys,
            turns: &mut initial,
        }
        .into();
        let section = initial[0].key.clone();
        let item = initial[0].item_keys[0].clone();
        let mut expanded = Vec::from(GroupedTurns {
            items: vec![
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
            loaded_start: 0,
        });
        let () = AssignedTurns {
            keys: &mut keys,
            turns: &mut expanded,
        }
        .into();
        assert_eq!(expanded[0].key, section);
        assert_eq!(expanded[0].item_keys[1], item);
        assert_ne!(expanded[0].item_keys[0], item);
        assert_eq!(
            Excerpt::try_from(&expanded[0]).unwrap().target,
            format!("chat-item-{}", URL_SAFE_NO_PAD.encode("first-prompt"))
        );
    }

    #[test]
    fn sticky_prompts_keep_their_own_message_targets_across_turns() {
        let turns = Vec::from(GroupedTurns {
            items: vec![
                ChatItem::from("First request"),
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
                ChatItem::from("Second request"),
                ChatItem::Turn(ChatTurn {
                    rows: vec![ChatTurnRow::Text {
                        index: 2,
                        text: "Another answer".into(),
                    }],
                    ..Default::default()
                }),
            ],
            loaded_start: 8,
        });
        assert_eq!(turns.len(), 2);
        let first = Excerpt::try_from(&turns[0]).unwrap();
        let second = Excerpt::try_from(&turns[1]).unwrap();
        assert_eq!(String::from(&first), "First request");
        assert_eq!(first.target, "chat-item-8");
        assert_eq!(second.target, "chat-item-10");
        assert_eq!(String::from(&second), "Second request");
    }

    #[test]
    fn sticky_history_without_a_loaded_prompt_does_not_borrow_the_next_prompts_text() {
        let turns = Vec::from(GroupedTurns {
            items: vec![
                ChatItem::Turn(ChatTurn {
                    rows: vec![ChatTurnRow::Text {
                        index: 3,
                        text: "Earlier answer".into(),
                    }],
                    ..Default::default()
                }),
                ChatItem::from("Next request"),
                ChatItem::Turn(ChatTurn {
                    rows: vec![ChatTurnRow::Text {
                        index: 1,
                        text: "Next answer".into(),
                    }],
                    ..Default::default()
                }),
            ],
            loaded_start: 24,
        });
        assert!(Excerpt::try_from(&turns[0]).is_err());
        assert_eq!(Excerpt::try_from(&turns[1]).unwrap().target, "chat-item-25");
    }

    #[test]
    fn sticky_prompts_show_attachment_names_when_the_message_has_no_text() {
        let turns = Vec::from(GroupedTurns {
            items: vec![ChatItem::User {
                event_id: String::new(),
                text: String::new(),
                context: None,
                created_at_ms: 0,
                attachments: vec![ChatAttachment {
                    name: "recording.mov".into(),
                    ..Default::default()
                }],
            }],
            loaded_start: 0,
        });
        let excerpt = Excerpt::try_from(&turns[0]).unwrap();
        assert_eq!(String::from(&excerpt), "recording.mov");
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
        let mut original = Vec::from(GroupedTurns {
            items: vec![item.clone()],
            loaded_start: 24,
        });
        let () = AssignedTurns {
            keys: &mut keys,
            turns: &mut original,
        }
        .into();
        let key = original[0].key.clone();
        let mut expanded = Vec::from(GroupedTurns {
            items: vec![ChatItem::from("Earlier prompt"), item],
            loaded_start: 23,
        });
        let () = AssignedTurns {
            keys: &mut keys,
            turns: &mut expanded,
        }
        .into();
        assert_eq!(expanded[0].key, key);
        assert_eq!(
            Excerpt::try_from(&expanded[0]).unwrap().target,
            "chat-item-23"
        );
    }

    #[test]
    fn turn_awaits_assistant_only_before_first_reply_block() {
        let waiting = Vec::from(GroupedTurns {
            items: vec![ChatItem::from("Compare flights")],
            loaded_start: 0,
        });
        assert!(bool::from(&waiting[0]));

        let answered = Vec::from(GroupedTurns {
            items: vec![
                ChatItem::from("Compare flights"),
                ChatItem::Turn(ChatTurn {
                    rows: vec![ChatTurnRow::Text {
                        index: 0,
                        text: "Checking fares".into(),
                    }],
                    ..Default::default()
                }),
            ],
            loaded_start: 0,
        });
        assert!(!bool::from(&answered[0]));
    }
}

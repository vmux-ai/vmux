use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use base64::Engine;
use dioxus::prelude::*;
use vmux_api::chat::{ChatTurn, ChatTurnRow};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView};

use super::super::activity::ActivityIconView;
use super::AssistantTurn;
use super::block::TurnBlock;
use crate::activity::ActivityIcon;

#[component]
pub fn TurnView(
    turn_index: usize,
    turn: ChatTurn,
    agent_id: String,
    agent_name: String,
    agent_avatar: Option<String>,
    agent_color: String,
    #[props(default)] latest: bool,
) -> Element {
    let _ = latest;
    let row_keys = use_hook(|| Rc::new(RefCell::new(RowKeys::default())));
    let mut ids = use_signal(|| Rc::<[String]>::from(turn.block_ids.clone()));
    if ids.peek().as_ref() != turn.block_ids.as_slice() {
        ids.set(Rc::from(turn.block_ids.clone()));
    }
    use_context_provider(|| BlockIdentity(ids));
    let stable_keys = row_keys.borrow_mut().assign(&turn.rows, &turn.block_ids);
    let key = turn_index;
    let turn = &turn;
    let reconnecting = matches!(turn.rows.last(), Some(ChatTurnRow::Reconnect { .. }));
    let active_row_index = if turn.running && !reconnecting {
        turn.rows.last().and_then(|row| match row {
            ChatTurnRow::Text { .. } | ChatTurnRow::Reconnect { .. } => None,
            _ => Some(row.index()),
        })
    } else {
        None
    };
    let show_initial_thinking = turn.running && !reconnecting && turn.rows.is_empty();
    let live_text_index = turn
        .running
        .then(|| {
            turn.rows.iter().rev().find_map(|row| match row {
                ChatTurnRow::Text { index, .. } => Some(*index),
                _ => None,
            })
        })
        .flatten();
    let duration_label = turn.duration_secs.map(|duration| {
        if turn.step_count == 0 {
            let elapsed = Elapsed(duration).to_string();
            translate_with(
                "agent-worked-for",
                &[("duration", TranslationValue::String(&elapsed))],
            )
        } else if turn.step_count == 1 {
            let elapsed = Elapsed(duration).to_string();
            translate_with(
                "agent-worked-for-steps",
                &[
                    ("duration", TranslationValue::String(&elapsed)),
                    ("count", TranslationValue::Number(1)),
                ],
            )
        } else {
            let elapsed = Elapsed(duration).to_string();
            translate_with(
                "agent-worked-for-steps",
                &[
                    ("duration", TranslationValue::String(&elapsed)),
                    ("count", TranslationValue::Number(turn.step_count as i64)),
                ],
            )
        }
    });
    rsx! {
        div {
            class: "flex w-full flex-col gap-1 [contain-intrinsic-size:auto_120px] [content-visibility:auto]",
            "data-vmux-scroll-layout": "",
            if !turn.rows.is_empty() || turn.running || duration_label.is_some() {
                AssistantTurn {
                    agent_id,
                    name: agent_name,
                    avatar_src: agent_avatar,
                    avatar_background: agent_color,
                    copy_text: turn.copy_text.clone(),
                    created_at_ms: turn.created_at_ms,
                    for (row, identity) in turn.rows.iter().cloned().zip(stable_keys) {
                        TurnRow {
                            key: "{identity}",
                            identity,
                            turn_index: key,
                            streaming: live_text_index == Some(row.index()),
                            active: active_row_index == Some(row.index()),
                            expanded: false,
                            row,
                        }
                    }
                    if show_initial_thinking {
                        div { class: "flex items-center gap-1.5 px-1.5 py-0.5 text-xs text-muted-foreground",
                            ActivityIconView { kind: ActivityIcon::Thinking }
                            span { class: "chat-active-shimmer font-medium", {translate("agent-thinking")} }
                        }
                    } else if !turn.running && let Some(label) = duration_label {
                        div { class: "flex items-center gap-1.5 px-1.5 pt-0.5 text-[11px] text-muted-foreground/60",
                            span { class: "tabular-nums", "{label}" }
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct BlockIdentity(Signal<Rc<[String]>>);

impl BlockIdentity {
    pub(super) fn source(index: u32) -> Option<String> {
        let identity = try_consume_context::<Self>()?;
        identity
            .0
            .read()
            .get(index as usize)
            .filter(|id| !id.is_empty())
            .cloned()
    }

    pub(super) fn key(index: u32) -> String {
        Self::source(index).unwrap_or_else(|| index.to_string())
    }

    pub(super) fn anchor(index: u32, kind: &str) -> String {
        let id = Self::key(index);
        let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(id);
        format!("chat-{kind}-{encoded}")
    }

    pub(super) fn disclosure(index: u32, kind: &str) -> String {
        Self::source(index)
            .map(|id| format!("{id}:{kind}"))
            .unwrap_or_default()
    }
}

#[derive(Default)]
pub(super) struct RowKeys(HashMap<String, String>);

impl RowKeys {
    pub(super) fn assign(&mut self, rows: &[ChatTurnRow], ids: &[String]) -> Vec<String> {
        let mut next = HashMap::new();
        let mut keys = Vec::new();
        for row in rows {
            let indices = match row {
                ChatTurnRow::FinishedTools { calls, .. } => {
                    calls.iter().map(|call| call.index).collect::<Vec<_>>()
                }
                _ => vec![row.index()],
            };
            let mut members = Vec::new();
            for index in indices {
                let id = ids
                    .get(index as usize)
                    .filter(|id| !id.is_empty())
                    .cloned()
                    .unwrap_or_else(|| index.to_string());
                members.push(id);
            }
            let key = members
                .iter()
                .find_map(|id| self.0.get(id))
                .cloned()
                .unwrap_or_else(|| members[0].clone());
            for id in members {
                next.insert(id, key.clone());
            }
            keys.push(key);
        }
        self.0 = next;
        keys
    }
}

#[component]
fn TurnRow(
    identity: String,
    row: ChatTurnRow,
    turn_index: usize,
    streaming: bool,
    active: bool,
    expanded: bool,
) -> Element {
    let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&identity);
    let id = if identity.parse::<usize>().is_ok() {
        format!("chat-row-{turn_index}-{encoded}")
    } else {
        format!("chat-row-{encoded}")
    };
    rsx! {
        div { id, "data-vmux-scroll-anchor": "",
            TurnBlock { identity, row, turn_index, streaming, active, expanded }
        }
    }
}

pub(super) const ROW_SUMMARY: &str = "flex min-h-5 cursor-pointer select-none items-center gap-1.5 list-none [&::-webkit-details-marker]:hidden";

#[component]
pub(super) fn DisclosureIcon() -> Element {
    rsx! {
        span { class: "disclosure-icon flex size-3 shrink-0 items-center justify-center text-muted-foreground/70", aria_hidden: "true",
            LineIconView { icon: LineIcon::ChevronDown, class: "size-3" }
        }
    }
}

struct Elapsed(u32);

impl std::fmt::Display for Elapsed {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.0 >= 60 {
            return write!(formatter, "{}:{:02}", self.0 / 60, self.0 % 60);
        }
        write!(formatter, "{}s", self.0)
    }
}

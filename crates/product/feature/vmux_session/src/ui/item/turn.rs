use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use base64::Engine;
use dioxus::prelude::*;
use vmux_api::chat::{ChatBlock, ChatTurn, ChatTurnRow, WORKING_VERB_IDS};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView};
use vmux_ui::platform::Platform;

use super::AssistantTurn;
use super::block::TurnBlock;

pub(super) struct ToolDisclosure<'a> {
    turn: &'a ChatTurn,
    latest: bool,
    last_text: Option<usize>,
    completed: HashSet<&'a str>,
}

impl<'a> ToolDisclosure<'a> {
    pub(super) fn new(turn: &'a ChatTurn, latest: bool) -> Self {
        let mut last_text = None;
        let mut completed = HashSet::new();
        for (index, block) in turn.blocks.iter().enumerate() {
            match block {
                ChatBlock::Text(text) if !text.trim().is_empty() => last_text = Some(index),
                ChatBlock::ToolResult { call_id, .. } => {
                    completed.insert(call_id.as_str());
                }
                _ => {}
            }
        }
        Self {
            turn,
            latest,
            last_text,
            completed,
        }
    }

    pub(super) fn expanded(&self, row: &ChatTurnRow) -> bool {
        if !self.latest {
            return false;
        }
        let ChatTurnRow::FinishedTools { calls, .. } = row else {
            return false;
        };
        for call in calls {
            if self
                .last_text
                .is_none_or(|index| call.index as usize > index)
            {
                return true;
            }
            if let Some(ChatBlock::ToolUse { call_id, .. }) =
                self.turn.blocks.get(call.index as usize)
                && !self.completed.contains(call_id.as_str())
            {
                return true;
            }
        }
        false
    }
}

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
    let row_keys = use_hook(|| Rc::new(RefCell::new(RowKeys::default())));
    let mut ids = use_signal(|| Rc::<[String]>::from(turn.block_ids.clone()));
    if ids.peek().as_ref() != turn.block_ids.as_slice() {
        ids.set(Rc::from(turn.block_ids.clone()));
    }
    use_context_provider(|| BlockIdentity(ids));
    let stable_keys = row_keys.borrow_mut().assign(&turn.rows, &turn.block_ids);
    let key = turn_index;
    let turn = &turn;
    let tools = ToolDisclosure::new(turn, latest);
    let reconnecting = matches!(turn.rows.last(), Some(ChatTurnRow::Reconnect { .. }));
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
            class: "flex w-full flex-col gap-2 [contain-intrinsic-size:auto_180px] [content-visibility:auto]",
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
                            expanded: tools.expanded(&row),
                            row,
                        }
                    }
                    if turn.running && !reconnecting {
                        WorkingIndicator {}
                    } else if let Some(label) = duration_label {
                        div { class: "flex items-center gap-2 text-xs text-muted-foreground/70",
                            span { class: "h-1.5 w-1.5 rounded-full bg-[color:var(--agent-accent)]" }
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
            TurnBlock { identity, row, turn_index, streaming, expanded }
        }
    }
}

pub(super) const ROW_SUMMARY: &str = "flex min-h-6 cursor-pointer select-none items-center gap-2 list-none [&::-webkit-details-marker]:hidden";

#[component]
pub(super) fn DisclosureIcon() -> Element {
    rsx! {
        span { class: "disclosure-icon flex size-3 shrink-0 items-center justify-center text-muted-foreground", aria_hidden: "true",
            LineIconView { icon: LineIcon::ChevronDown, class: "size-3" }
        }
    }
}

#[component]
pub fn WorkingIndicator() -> Element {
    let mut elapsed = use_signal(|| 0u32);
    let mut verb = use_signal(|| translate("agent-working-working"));
    use_future(move || async move {
        loop {
            Platform::sleep(1000).await;
            elapsed.set(elapsed() + 1);
        }
    });
    use_future(move || async move {
        loop {
            Platform::sleep(2500).await;
            verb.set(translate(
                WORKING_VERB_IDS[Platform::random_index(WORKING_VERB_IDS.len())],
            ));
        }
    });
    let verb_text = verb();
    let elapsed_text = Elapsed(elapsed()).to_string();
    rsx! {
        div { class: "flex items-center gap-2 px-1 text-xs text-muted-foreground",
            span { class: "animate-pulse font-medium motion-reduce:animate-none", "{verb_text}" }
            span { class: "flex items-end gap-0.5 text-[color:var(--agent-accent)]",
                span { class: "h-1 w-1 animate-bounce rounded-full bg-current motion-reduce:animate-none" }
                span { class: "h-1 w-1 animate-bounce rounded-full bg-current [animation-delay:120ms] motion-reduce:animate-none" }
                span { class: "h-1 w-1 animate-bounce rounded-full bg-current [animation-delay:240ms] motion-reduce:animate-none" }
            }
            span { class: "tabular-nums text-xs", "{elapsed_text}" }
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

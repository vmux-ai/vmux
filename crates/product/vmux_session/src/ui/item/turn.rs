use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::iter;
use std::rc::Rc;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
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
    #[props(default)] retry_action: Option<EventHandler<()>>,
    #[props(default)] latest: bool,
) -> Element {
    let _ = latest;
    let row_keys = use_hook(|| Rc::new(RefCell::new(RowKeys::default())));
    let mut ids = use_signal(|| Rc::<[String]>::from(turn.block_ids.clone()));
    if ids.peek().as_ref() != turn.block_ids.as_slice() {
        ids.set(Rc::from(turn.block_ids.clone()));
    }
    use_context_provider(|| BlockIdentity(ids));
    let stable_keys = {
        let mut row_keys = row_keys.borrow_mut();
        row_keys.extend(iter::once((
            turn.rows.as_slice(),
            turn.block_ids.as_slice(),
        )));
        row_keys.keys.clone()
    };
    let key = turn_index;
    let turn = &turn;
    let reconnecting = matches!(turn.rows.last(), Some(ChatTurnRow::Reconnect { .. }));
    let active_row_index = if turn.running && !reconnecting {
        turn.rows.last().and_then(|row| match row {
            ChatTurnRow::Text { .. } | ChatTurnRow::Reconnect { .. } => None,
            _ => Some(u32::from(row)),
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
    let segments = TurnSegments::from((
        turn.rows.as_slice(),
        stable_keys.as_slice(),
        turn.running && !reconnecting,
        duration_label.as_deref(),
    ));
    let consumed_duration = segments.used_duration;
    rsx! {
        div {
            class: "flex w-full flex-col gap-1 [contain-intrinsic-size:auto_120px] [content-visibility:auto]",
            "data-vmux-scroll-layout": "",
            if !turn.rows.is_empty() || duration_label.is_some() {
                AssistantTurn {
                    agent_id,
                    name: agent_name,
                    avatar_src: agent_avatar,
                    avatar_background: agent_color,
                    copy_text: turn.copy_text.clone(),
                    created_at_ms: turn.created_at_ms,
                    retry_action: (!turn.running).then_some(retry_action).flatten(),
                    for segment in segments.items {
                        if let Some(label) = segment.label {
                            ActivityLog {
                                key: "{segment.identity}",
                                identity: segment.identity,
                                turn_index: key,
                                label,
                                active: segment.active,
                                active_row_index,
                                rows: segment.rows,
                            }
                        } else if let Some((identity, row)) = segment.rows.into_iter().next() {
                            TurnRow {
                                key: "{identity}",
                                identity,
                                turn_index: key,
                                streaming: live_text_index == Some(u32::from(&row)),
                                active: active_row_index == Some(u32::from(&row)),
                                expanded: false,
                                row,
                            }
                        }
                    }
                    if show_initial_thinking {
                        div { class: "flex items-center gap-1.5 px-1.5 py-0.5 text-xs text-muted-foreground",
                            ActivityIconView { kind: ActivityIcon::Thinking }
                            span { class: "chat-active-shimmer font-medium", {translate("agent-thinking")} }
                        }
                    } else if !turn.running && !consumed_duration && let Some(label) = duration_label {
                        div { class: "flex items-center gap-1.5 px-1 pt-0.5 text-[11px] text-muted-foreground",
                            span { class: "tabular-nums", "{label}" }
                        }
                    }
                }
            }
        }
    }
}

struct TurnSegment {
    identity: String,
    label: Option<String>,
    active: bool,
    rows: Vec<(String, ChatTurnRow)>,
}

struct TurnSegments {
    items: Vec<TurnSegment>,
    used_duration: bool,
}

impl From<(&[ChatTurnRow], &[String], bool, Option<&str>)> for TurnSegments {
    fn from(
        (rows, keys, running, duration_label): (&[ChatTurnRow], &[String], bool, Option<&str>),
    ) -> Self {
        let mut raw: Vec<Result<(String, ChatTurnRow), Vec<(String, ChatTurnRow)>>> = Vec::new();
        for (row, key) in rows.iter().cloned().zip(keys.iter().cloned()) {
            if matches!(
                row,
                ChatTurnRow::Text { .. } | ChatTurnRow::Reconnect { .. }
            ) {
                raw.push(Ok((key, row)));
            } else if let Some(Err(batch)) = raw.last_mut() {
                batch.push((key, row));
            } else {
                raw.push(Err(vec![(key, row)]));
            }
        }
        let log_count = raw.iter().filter(|entry| entry.is_err()).count();
        let last_log = raw.iter().rposition(|entry| entry.is_err());
        let mut used_duration = false;
        let mut items = Vec::with_capacity(raw.len());
        for (idx, entry) in raw.into_iter().enumerate() {
            match entry {
                Ok((identity, row)) => items.push(TurnSegment {
                    identity: identity.clone(),
                    label: None,
                    active: false,
                    rows: vec![(identity, row)],
                }),
                Err(batch) => {
                    let identity = batch
                        .first()
                        .map(|(key, _)| format!("{key}:log"))
                        .unwrap_or_default();
                    let active = running && last_log == Some(idx);
                    let label = if !running
                        && log_count == 1
                        && let Some(label) = duration_label
                    {
                        used_duration = true;
                        label.to_string()
                    } else {
                        String::from(ActivitySummary(&batch, active))
                    };
                    items.push(TurnSegment {
                        identity,
                        label: Some(label),
                        active,
                        rows: batch,
                    });
                }
            }
        }
        Self {
            items,
            used_duration,
        }
    }
}

#[derive(Clone, Copy)]
struct ActivitySummary<'a>(&'a [(String, ChatTurnRow)], bool);

impl From<ActivitySummary<'_>> for String {
    fn from(summary: ActivitySummary<'_>) -> Self {
        let mut tool_count: i64 = 0;
        let mut has_thinking = false;
        let mut has_plan = false;
        for (_, row) in summary.0 {
            match row {
                ChatTurnRow::Tool(_)
                | ChatTurnRow::Subagent(_)
                | ChatTurnRow::Diff(_)
                | ChatTurnRow::ToolResult { .. } => tool_count += 1,
                ChatTurnRow::FinishedTools { calls, .. } => tool_count += calls.len() as i64,
                ChatTurnRow::Thinking { .. } => has_thinking = true,
                ChatTurnRow::Plan { .. } => has_plan = true,
                ChatTurnRow::Text { .. } | ChatTurnRow::Reconnect { .. } => {}
            }
        }
        if summary.1 {
            let suffix = (tool_count > 0).then(|| {
                translate_with(
                    "agent-tool-calls",
                    &[("count", TranslationValue::Number(tool_count))],
                )
            });
            let head = match summary.0.last().map(|(_, row)| row) {
                Some(ChatTurnRow::Tool(call)) => Some(if !call.fallback_label.is_empty() {
                    call.fallback_label.clone()
                } else {
                    call.name.clone()
                }),
                Some(ChatTurnRow::Thinking { .. }) => Some(translate("agent-thinking")),
                Some(ChatTurnRow::Plan { .. }) => Some(translate("agent-plan")),
                Some(ChatTurnRow::Diff(diff)) => {
                    Some(format!("{} {}", translate("agent-edited"), diff.name))
                }
                _ => None,
            };
            if let Some(head) = head {
                return match suffix {
                    Some(count_label)
                        if tool_count > 1
                            || matches!(
                                summary.0.last().map(|(_, r)| r),
                                Some(ChatTurnRow::Thinking { .. })
                            ) =>
                    {
                        format!("{head} · {count_label}")
                    }
                    _ => head,
                };
            }
        }
        if tool_count > 0 {
            translate_with(
                "agent-tool-calls",
                &[("count", TranslationValue::Number(tool_count))],
            )
        } else if has_plan {
            translate("agent-plan")
        } else if has_thinking {
            translate("agent-thinking")
        } else {
            translate_with(
                "agent-tool-calls",
                &[("count", TranslationValue::Number(summary.0.len() as i64))],
            )
        }
    }
}

#[component]
fn ActivityLog(
    identity: String,
    turn_index: usize,
    label: String,
    active: bool,
    active_row_index: Option<u32>,
    rows: Vec<(String, ChatTurnRow)>,
) -> Element {
    let encoded = URL_SAFE_NO_PAD.encode(&identity);
    let id = format!("chat-log-{turn_index}-{encoded}");
    let label_class = if active {
        "chat-active-shimmer font-medium tabular-nums"
    } else {
        "tabular-nums"
    };
    rsx! {
        div { id, "data-vmux-scroll-anchor": "",
            details { class: "disclosure text-xs text-muted-foreground", open: false, "data-vmux-disclosure-key": "{identity}",
                summary { class: "inline-flex min-h-5 cursor-pointer select-none items-center gap-1.5 rounded px-1 py-0.5 text-xs text-muted-foreground list-none transition-colors hover:text-foreground [&::-webkit-details-marker]:hidden",
                    if active {
                        ActivityIconView { kind: ActivityIcon::Thinking }
                    }
                    DisclosureIcon {}
                    span { class: "{label_class}", "{label}" }
                }
                div { class: "mt-1 flex flex-col gap-0.5 border-l border-border pl-2",
                    for (row_identity, row) in rows {
                        TurnRow {
                            key: "{row_identity}",
                            identity: row_identity,
                            turn_index,
                            streaming: false,
                            active: active_row_index == Some(u32::from(&row)),
                            expanded: false,
                            row,
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct BlockIdentity(pub(super) Signal<Rc<[String]>>);

#[derive(Default)]
pub(super) struct RowKeys {
    map: HashMap<String, String>,
    keys: Vec<String>,
}

impl<'a> Extend<(&'a [ChatTurnRow], &'a [String])> for RowKeys {
    fn extend<T: IntoIterator<Item = (&'a [ChatTurnRow], &'a [String])>>(&mut self, iter: T) {
        for (rows, ids) in iter {
            let mut next = HashMap::new();
            let mut keys = Vec::new();
            for row in rows {
                let indices = match row {
                    ChatTurnRow::FinishedTools { calls, .. } => {
                        calls.iter().map(|call| call.index).collect::<Vec<_>>()
                    }
                    _ => vec![u32::from(row)],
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
                    .find_map(|id| self.map.get(id))
                    .cloned()
                    .unwrap_or_else(|| members[0].clone());
                for id in members {
                    next.insert(id, key.clone());
                }
                keys.push(key);
            }
            self.map = next;
            self.keys = keys;
        }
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
    let encoded = URL_SAFE_NO_PAD.encode(&identity);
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

impl fmt::Display for Elapsed {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0 >= 60 {
            return write!(formatter, "{}:{:02}", self.0 / 60, self.0 % 60);
        }
        write!(formatter, "{}s", self.0)
    }
}

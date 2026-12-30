use bevy_app::{App, Plugin as BevyPlugin, Update};
use bevy_ecs::prelude::*;
use vmux_api::protocol::AgentPromptEnvelope;
use vmux_api::session::{AssistantBlock, Message};
pub use vmux_contract::session::history::{
    Applied, Boundary, Committed, FileFacts, MoreRequest, Page, Prepare, Read, Ready, Received,
    Versions, Window,
};
use vmux_ecs::{EntityTarget, SessionSet};

use crate::{ProviderKind, ProviderSessionId, Session, SessionId, TranscriptReadySet};

pub struct HistoryPlugin;

impl BevyPlugin for HistoryPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(crate::conversation::ConversationPlugin)
            .configure_sets(
                Update,
                (
                    SessionSet::HistoryPrepare,
                    SessionSet::HistoryReady,
                    SessionSet::TranscriptReady,
                )
                    .chain(),
            )
            .configure_sets(
                Update,
                (
                    Prepare.in_set(SessionSet::HistoryPrepare),
                    Ready.in_set(SessionSet::HistoryReady),
                    TranscriptReadySet.in_set(SessionSet::TranscriptReady),
                ),
            )
            .add_message::<Received>()
            .add_message::<Committed>()
            .add_message::<MoreRequest>()
            .add_systems(Update, cancel.before(SessionSet::HistoryPrepare));
    }
}

pub(crate) struct HistoryMessageMatch<'a>(pub(crate) &'a Message, pub(crate) &'a Message);

impl From<HistoryMessageMatch<'_>> for bool {
    fn from(HistoryMessageMatch(left, right): HistoryMessageMatch<'_>) -> Self {
        match (left, right) {
            (
                Message::User {
                    text: a,
                    attachments: x,
                },
                Message::User {
                    text: b,
                    attachments: y,
                },
            ) => {
                let da = AgentPromptEnvelope::new(a).display().unwrap_or(a);
                let db = AgentPromptEnvelope::new(b).display().unwrap_or(b);
                da == db && x == y
            }
            (Message::Assistant { blocks: a }, Message::Assistant { blocks: b }) => {
                match (a.as_slice(), b.as_slice()) {
                    (
                        [
                            AssistantBlock::ToolUse {
                                call_id: a,
                                args: x,
                                ..
                            },
                        ],
                        [
                            AssistantBlock::ToolUse {
                                call_id: b,
                                args: y,
                                ..
                            },
                        ],
                    ) => {
                        a == b
                            && (x == y
                                || serde_json::from_str::<serde_json::Value>(x)
                                    .ok()
                                    .is_some_and(|xv| {
                                        serde_json::from_str::<serde_json::Value>(y).ok().as_ref()
                                            == Some(&xv)
                                    }))
                    }
                    _ => a == b,
                }
            }
            _ => left == right,
        }
    }
}

pub(crate) struct HistoryDiff<'a> {
    pub(crate) known: &'a [Message],
    pub(crate) incoming: Vec<Message>,
}

impl From<HistoryDiff<'_>> for Vec<Message> {
    fn from(diff: HistoryDiff<'_>) -> Self {
        let [known, incoming] = [diff.known, diff.incoming.as_slice()].map(|messages| {
            let mut units = Self::new();
            for message in messages {
                match message {
                    Message::Assistant { blocks } => {
                        for block in blocks {
                            units.push(Message::Assistant {
                                blocks: vec![block.clone()],
                            });
                        }
                    }
                    _ => units.push(message.clone()),
                }
            }
            units
        });
        if incoming.is_empty() {
            return incoming;
        }
        let mut prefix = vec![0usize; incoming.len()];
        for position in 1..incoming.len() {
            let mut matched = prefix[position - 1];
            while matched > 0
                && !bool::from(HistoryMessageMatch(&incoming[position], &incoming[matched]))
            {
                matched = prefix[matched - 1];
            }
            if bool::from(HistoryMessageMatch(&incoming[position], &incoming[matched])) {
                matched += 1;
            }
            prefix[position] = matched;
        }
        let mut overlap = 0usize;
        for message in &known {
            while overlap > 0
                && (overlap == incoming.len()
                    || !bool::from(HistoryMessageMatch(message, &incoming[overlap])))
            {
                overlap = prefix[overlap - 1];
            }
            if overlap < incoming.len()
                && bool::from(HistoryMessageMatch(message, &incoming[overlap]))
            {
                overlap += 1;
            }
        }
        incoming[overlap..].to_vec()
    }
}

fn cancel(
    reads: Populated<(Entity, &ChildOf, &Read), Without<Applied>>,
    sessions: Query<
        (
            &SessionId,
            &ProviderKind,
            &ProviderSessionId,
            &EntityTarget<Read>,
        ),
        With<Session>,
    >,
    mut committed: MessageWriter<Committed>,
    mut commands: Commands,
) {
    for (operation, parent, read) in &reads {
        let matches = sessions.get(parent.parent()).is_ok_and(
            |(current_sid, current_kind, current_provider, pending)| {
                current_sid == &read.session
                    && current_kind == &read.source.kind
                    && current_provider == &read.source.id
                    && vmux_ecs::EntityTargetOps(*pending).entity() == operation
            },
        );
        if !matches {
            commands.entity(operation).remove::<Read>();
            committed.write(Committed {
                operation,
                result: Ok(false),
            });
        }
    }
}

#[cfg(test)]
mod tests;

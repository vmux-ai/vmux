use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use bevy_app::{App, Plugin as BevyPlugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::session::{AssistantBlock, Message};
use vmux_ecs::{CreatedAt, EntityTarget, Order};

use crate::{
    ConversationEvent, EventIdentity, MessageContent, ProviderKind, ProviderSessionId,
    ProviderSessionKey, Session, SessionId, TranscriptReadySet,
};

pub struct HistoryPlugin;

impl BevyPlugin for HistoryPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(crate::conversation::ConversationPlugin)
            .configure_sets(Update, (Prepare, Ready, TranscriptReadySet).chain())
            .add_message::<Received>()
            .add_message::<Committed>()
            .add_message::<MoreRequest>()
            .add_systems(Update, cancel.before(Prepare));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Prepare;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ready;

#[derive(Component, Clone)]
pub struct Read {
    pub(super) session: SessionId,
    pub(super) source: ProviderSessionKey,
    pub(super) fingerprint: u64,
    pub(super) failed: bool,
}

#[derive(Component)]
pub struct Applied;

#[derive(Component, Clone, Debug)]
pub struct Window {
    pub generation: u64,
    pub request_id: u64,
    pub has_older: bool,
    pub loading: bool,
    before: Option<Boundary>,
}

impl Window {
    pub(super) fn observe(
        previous: Option<Self>,
        generation: u64,
        before: Option<Boundary>,
        page: Option<Page>,
    ) -> Self {
        if let Some(mut previous) = previous
            && previous.generation == generation
        {
            if page.is_some() {
                previous.before = before;
                previous.has_older = before.is_some();
            } else if let (Some(current), Some(incoming)) = (previous.before, before) {
                previous.before = Some(current.min(incoming));
            }
            return previous;
        }
        Self {
            generation,
            request_id: 0,
            has_older: before.is_some(),
            loading: false,
            before,
        }
    }
}

pub struct WindowOps<'a>(pub &'a Window);

impl WindowOps<'_> {
    pub(super) fn matches(&self, page: Page) -> bool {
        self.0.generation == page.generation && self.0.request_id == page.request_id
    }

    pub(super) fn pending(&self, page: Page) -> bool {
        self.matches(page) && self.0.loading && self.0.before == Some(page.before)
    }
}

pub struct WindowMut<'a>(pub &'a mut Window);

impl WindowMut<'_> {
    pub fn begin(&mut self, generation: u64) -> Option<Page> {
        if self.0.generation != generation || self.0.loading || !self.0.has_older {
            return None;
        }
        let before = self.0.before?;
        self.0.request_id = self.0.request_id.checked_add(1)?;
        self.0.loading = true;
        Some(Page {
            generation,
            request_id: self.0.request_id,
            before,
        })
    }

    pub fn finish(&mut self, page: Page) {
        if WindowOps(self.0).matches(page) {
            self.0.loading = false;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Boundary {
    pub byte: u64,
    pub message: usize,
}

#[derive(Component, Clone, Copy, Debug)]
pub struct Page {
    pub generation: u64,
    pub request_id: u64,
    pub before: Boundary,
}

#[derive(Message, Clone, Debug)]
pub struct MoreRequest {
    pub session: SessionId,
    pub generation: u64,
}

#[derive(Message, Clone)]
pub struct Received {
    pub operation: Entity,
    pub entries: Vec<(Option<String>, Message)>,
    pub tail: bool,
    pub error: Option<String>,
    pub updated_at: i64,
    pub file: Option<FileFacts>,
}

#[derive(Clone, Debug)]
pub struct FileFacts {
    pub identity: String,
    pub prefix: Vec<u8>,
    pub length: u64,
    pub cursor: u64,
    pub positions: Vec<(u64, usize)>,
    pub before: Option<Boundary>,
}

impl Received {
    pub fn messages(messages: Vec<Message>, tail: bool) -> Self {
        let mut entries = Vec::with_capacity(messages.len());
        for message in messages {
            entries.push((None, message));
        }
        Self {
            operation: Entity::PLACEHOLDER,
            entries,
            tail,
            error: None,
            updated_at: 0,
            file: None,
        }
    }
}

#[derive(Message)]
pub struct Committed {
    pub operation: Entity,
    pub result: Result<bool, String>,
}

#[derive(SystemParam)]
pub struct Versions<'w, 's> {
    sessions: Query<
        'w,
        's,
        (
            &'static SessionId,
            &'static ProviderKind,
            &'static ProviderSessionId,
        ),
        With<Session>,
    >,
    children: Query<'w, 's, &'static Children, With<Session>>,
    files: Query<
        'w,
        's,
        (
            &'static ChildOf,
            &'static ProviderKind,
            &'static ProviderSessionId,
            &'static crate::conversation::FileHistory,
        ),
    >,
    events: Query<
        'w,
        's,
        (
            Ref<'static, EventIdentity>,
            Ref<'static, MessageContent>,
            Ref<'static, CreatedAt>,
            Option<&'static Order>,
        ),
        (
            With<ConversationEvent>,
            Without<crate::conversation::Retired>,
        ),
    >,
}

impl Versions<'_, '_> {
    pub fn file(&self, session: Entity) -> Option<FileFacts> {
        let (_, kind, provider) = self.sessions.get(session).ok()?;
        for (parent, file_kind, file_provider, file) in &self.files {
            if parent.parent() == session && file_kind == kind && file_provider == provider {
                return Some(crate::conversation::FileHistoryOps(file).facts());
            }
        }
        None
    }

    pub fn capture(&self, session: Entity, failed: bool) -> Option<Read> {
        let (sid, kind, provider) = self.sessions.get(session).ok()?;
        Some(Read {
            session: sid.clone(),
            source: ProviderSessionKey::new(kind.clone(), provider.clone()),
            fingerprint: self.fingerprint(session),
            failed,
        })
    }

    pub fn matches(&self, session: Entity, read: &Read) -> bool {
        self.sessions
            .get(session)
            .is_ok_and(|(sid, kind, provider)| {
                sid == &read.session && kind == &read.source.kind && provider == &read.source.id
            })
    }

    pub fn unchanged(&self, session: Entity, read: &Read) -> bool {
        self.fingerprint(session) == read.fingerprint
    }

    pub fn has_events(&self, session: Entity) -> bool {
        if let Ok(children) = self.children.get(session) {
            for child in children.iter() {
                if self.events.contains(child) {
                    return true;
                }
            }
        }
        false
    }

    pub(super) fn fingerprint(&self, session: Entity) -> u64 {
        let mut fingerprint = DefaultHasher::new();
        if let Ok(children) = self.children.get(session) {
            for child in children.iter() {
                let Ok((identity, content, created, order)) = self.events.get(child) else {
                    continue;
                };
                child.hash(&mut fingerprint);
                identity.last_changed().get().hash(&mut fingerprint);
                content.last_changed().get().hash(&mut fingerprint);
                created.last_changed().get().hash(&mut fingerprint);
                order.map(|order| order.0).hash(&mut fingerprint);
            }
        }
        fingerprint.finish()
    }

    fn tail(&self, session: Entity) -> Vec<Message> {
        let mut selected = BinaryHeap::new();
        if let Ok(children) = self.children.get(session) {
            for (position, child) in children.iter().enumerate() {
                let Ok((identity, _, _, order)) = self.events.get(child) else {
                    continue;
                };
                let key = (
                    crate::conversation::EventIdentityOps(&identity).order(order),
                    position,
                    child,
                );
                if selected.len() < 512 {
                    selected.push(Reverse(key));
                    continue;
                }
                if selected.peek().is_some_and(|Reverse(oldest)| *oldest < key) {
                    selected.pop();
                    selected.push(Reverse(key));
                }
            }
        }
        let mut ordered = Vec::with_capacity(selected.len());
        for Reverse(entry) in selected {
            ordered.push(entry);
        }
        ordered.sort_by_key(|(sequence, position, _)| (*sequence, *position));
        let mut messages = Vec::with_capacity(ordered.len());
        for (_, _, entity) in ordered {
            if let Ok((_, content, _, _)) = self.events.get(entity) {
                messages.push(content.0.clone());
            }
        }
        messages
    }

    fn units(messages: &[Message]) -> Vec<Message> {
        let mut units = Vec::new();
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
    }

    pub(super) fn same(left: &Message, right: &Message) -> bool {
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
                vmux_api::protocol::AgentPromptEnvelope::new(a)
                    .display()
                    .unwrap_or(a)
                    == vmux_api::protocol::AgentPromptEnvelope::new(b)
                        .display()
                        .unwrap_or(b)
                    && x == y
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
                        if a != b {
                            return false;
                        }
                        if x == y {
                            return true;
                        }
                        let Ok(x) = serde_json::from_str::<serde_json::Value>(x) else {
                            return false;
                        };
                        let Ok(y) = serde_json::from_str::<serde_json::Value>(y) else {
                            return false;
                        };
                        x == y
                    }
                    _ => a == b,
                }
            }
            _ => left == right,
        }
    }

    pub(super) fn unseen(&self, session: Entity, incoming: Vec<Message>) -> Vec<Message> {
        let known = Self::units(&self.tail(session));
        let incoming = Self::units(&incoming);
        if incoming.is_empty() {
            return incoming;
        }
        let mut prefix = vec![0usize; incoming.len()];
        for position in 1..incoming.len() {
            let mut matched = prefix[position - 1];
            while matched > 0 && !Self::same(&incoming[position], &incoming[matched]) {
                matched = prefix[matched - 1];
            }
            if Self::same(&incoming[position], &incoming[matched]) {
                matched += 1;
            }
            prefix[position] = matched;
        }
        let mut overlap = 0usize;
        for message in &known {
            while overlap > 0
                && (overlap == incoming.len() || !Self::same(message, &incoming[overlap]))
            {
                overlap = prefix[overlap - 1];
            }
            if overlap < incoming.len() && Self::same(message, &incoming[overlap]) {
                overlap += 1;
            }
        }
        incoming[overlap..].to_vec()
    }
}

fn cancel(
    reads: Query<(Entity, &ChildOf, &Read), Without<Applied>>,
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
                    && pending.entity() == operation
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

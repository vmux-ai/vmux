use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::session::{Message, SessionId};

use super::conversation::{ConversationEvent, EventIdentity, FileHistory, MessageContent, Retired};
use super::model::{ProviderKind, ProviderSessionId, ProviderSessionKey, Session};
use vmux_ecs::{CreatedAt, Order};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Prepare;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ready;

#[derive(Component, Clone)]
pub struct Read {
    pub session: SessionId,
    pub source: ProviderSessionKey,
    pub fingerprint: u64,
    pub failed: bool,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct Applied;

#[derive(Component, Clone, Debug)]
pub struct Window {
    pub generation: u64,
    pub request_id: u64,
    pub has_older: bool,
    pub loading: bool,
    pub before: Option<Boundary>,
}

impl From<(Option<Self>, u64, Option<Boundary>, Option<Page>)> for Window {
    fn from(
        (previous, generation, before, page): (Option<Self>, u64, Option<Boundary>, Option<Page>),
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

impl From<&FileHistory> for FileFacts {
    fn from(history: &FileHistory) -> Self {
        Self {
            before: None,
            identity: history.identity.clone(),
            prefix: history.prefix.clone(),
            length: history.length,
            cursor: history.cursor,
            positions: Vec::new(),
        }
    }
}

impl From<(Vec<Message>, bool)> for Received {
    fn from((messages, tail): (Vec<Message>, bool)) -> Self {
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
            &'static FileHistory,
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
        (With<ConversationEvent>, Without<Retired>),
    >,
}

impl Versions<'_, '_> {
    pub fn file(&self, session: Entity) -> Option<FileFacts> {
        let (_, kind, provider) = self.sessions.get(session).ok()?;
        for (parent, file_kind, file_provider, file) in &self.files {
            if parent.parent() == session && file_kind == kind && file_provider == provider {
                return Some(FileFacts::from(file));
            }
        }
        None
    }

    pub fn capture(&self, session: Entity, failed: bool) -> Option<Read> {
        let (sid, kind, provider) = self.sessions.get(session).ok()?;
        Some(Read {
            session: sid.clone(),
            source: ProviderSessionKey {
                kind: kind.clone(),
                id: provider.clone(),
            },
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
        self.children
            .get(session)
            .is_ok_and(|children| children.iter().any(|child| self.events.contains(child)))
    }

    pub fn fingerprint(&self, session: Entity) -> u64 {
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

    pub fn tail(&self, session: Entity) -> Vec<Message> {
        let mut selected = BinaryHeap::new();
        if let Ok(children) = self.children.get(session) {
            for (position, child) in children.iter().enumerate() {
                let Ok((identity, _, _, order)) = self.events.get(child) else {
                    continue;
                };
                let ord = order.map_or((true, identity.sequence), |order| {
                    (false, u64::from(order.0))
                });
                let key = (ord, position, child);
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
        let mut ordered: Vec<_> = selected.into_iter().map(|Reverse(entry)| entry).collect();
        ordered.sort_by_key(|(sequence, position, _)| (*sequence, *position));
        ordered
            .into_iter()
            .filter_map(|(_, _, entity)| {
                self.events.get(entity).ok().map(|(_, c, _, _)| c.0.clone())
            })
            .collect()
    }
}

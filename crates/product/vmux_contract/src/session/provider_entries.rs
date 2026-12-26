use std::cmp::Reverse;
use std::collections::HashMap;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;

use super::model::{AgentFamily, AgentId, ProviderKind, ProviderSessionId, SourceUpdatedAt};
use super::provider::{
    ArchiveObservedAt, Capability, ConversationTitle, Discovery, Entry, Generation, LastPrompt,
    Origin, Record, Source,
};
use vmux_ecs::{ArchivedAt, CreatedAt, Cwd, Description};

#[derive(SystemParam)]
pub struct Entries<'w, 's> {
    discovery: Query<'w, 's, &'static Discovery>,
    pub sources: Query<
        'w,
        's,
        (
            &'static AgentId,
            &'static Origin,
            &'static Capability,
            Option<&'static Name>,
        ),
        With<Source>,
    >,
    changes: Query<
        'w,
        's,
        (),
        (
            Or<(With<Source>, With<Entry>, With<Discovery>)>,
            Or<(
                Changed<Capability>,
                Changed<Discovery>,
                Changed<Generation>,
                Changed<Origin>,
                Changed<Name>,
                Changed<Description>,
                Changed<Cwd>,
                Changed<SourceUpdatedAt>,
                Changed<ConversationTitle>,
                Changed<LastPrompt>,
                Changed<ArchiveObservedAt>,
                Changed<ArchivedAt>,
                Added<Entry>,
            )>,
        ),
    >,
    removed_sources: RemovedComponents<'w, 's, Source>,
    removed_entries: RemovedComponents<'w, 's, Entry>,
    removed_archives: RemovedComponents<'w, 's, ArchivedAt>,
    pub records: Query<
        'w,
        's,
        (
            Entity,
            &'static ChildOf,
            &'static ProviderKind,
            &'static ProviderSessionId,
            &'static AgentId,
            &'static Name,
            &'static Description,
            &'static Cwd,
            &'static CreatedAt,
            &'static SourceUpdatedAt,
            &'static ConversationTitle,
            &'static LastPrompt,
            Option<&'static ArchivedAt>,
            Option<&'static ArchiveObservedAt>,
        ),
        With<Entry>,
    >,
}

impl Entries<'_, '_> {
    pub fn is_changed(&mut self) -> bool {
        let removed = self.removed_sources.read().count() > 0
            || self.removed_entries.read().count() > 0
            || self.removed_archives.read().count() > 0;
        !self.changes.is_empty() || removed
    }

    pub fn from_origin(&self, origin: Origin) -> Vec<Record<'_>> {
        self.records
            .iter()
            .filter_map(|(entity, parent, ..)| {
                self.sources
                    .get(parent.parent())
                    .is_ok_and(|(_, found, ..)| *found == origin)
                    .then(|| self.record(entity))
                    .flatten()
            })
            .collect()
    }

    pub fn allows_fallback(&self, family: &AgentFamily) -> bool {
        !self.sources.iter().any(|(agent, origin, capability, _)| {
            *origin == Origin::Acp
                && AgentFamily::of(&agent.0) == *family
                && *capability != Capability::Unsupported
        })
    }

    pub fn loading(&self) -> bool {
        self.discovery.iter().any(|discovery| !discovery.complete)
            || self.sources.iter().any(|(_, origin, capability, _)| {
                *capability == Capability::Pending
                    || *origin == Origin::Acp && *capability == Capability::Unprobed
            })
    }

    pub fn record(&self, entity: Entity) -> Option<Record<'_>> {
        let row = self.records.get(entity).ok()?;
        let (_, _, _, agent_name) = self.sources.get(row.1.parent()).ok()?;
        Some(Record {
            entity: row.0,
            source: row.1.parent(),
            kind: row.2,
            id: row.3,
            agent: row.4,
            name: row.5,
            description: row.6,
            cwd: row.7,
            created_at: row.8,
            updated_at: row.9,
            conversation_title: row.10,
            last_prompt: row.11,
            archived_at: row.12,
            archive_observed_at: row.13,
            agent_name,
        })
    }

    pub fn get(&self, kind: &str, sid: &str) -> Option<Record<'_>> {
        EntrySelection(self).get(kind, sid)
    }

    pub fn resolve(&self, kind: &str, sid: &str) -> Option<Record<'_>> {
        EntrySelection(self).resolve(kind, sid)
    }

    pub fn from_catalog(&self, catalog_id: &str) -> Option<Record<'_>> {
        EntrySelection(self).by_catalog_id(catalog_id)
    }

    pub fn selected(&self) -> Vec<Entity> {
        EntrySelection(self).selected()
    }

    pub fn association(
        &self,
        agent: &str,
        resume: &str,
        name: &str,
        cwd: &str,
        created_at: i64,
    ) -> Option<Record<'_>> {
        ProviderAssociation {
            entries: self,
            family: AgentFamily::of(agent),
        }
        .find(resume, name, cwd, created_at)
    }
}

struct EntrySelection<'a, 'w, 's>(&'a Entries<'w, 's>);

impl<'a> EntrySelection<'a, '_, '_> {
    fn get(&self, kind: &str, sid: &str) -> Option<Record<'a>> {
        let mut selected = None;
        let mut priority = None;
        for (entity, parent, entry_kind, id, _, _, _, _, _, updated, ..) in &self.0.records {
            if entry_kind.0 != kind || id.0 != sid {
                continue;
            }
            let Ok((_, origin, ..)) = self.0.sources.get(parent.parent()) else {
                continue;
            };
            let key = (*origin == Origin::Acp, updated.0, entity);
            if priority.is_none_or(|previous| key > previous) {
                priority = Some(key);
                selected = Some(entity);
            }
        }
        self.0.record(selected?)
    }

    fn resolve(&self, kind: &str, sid: &str) -> Option<Record<'a>> {
        let exact = self.get(kind, sid);
        let family = exact
            .as_ref()
            .map(|record| AgentFamily::of(&record.agent.0))
            .or_else(|| kind.strip_prefix("acp:").map(AgentFamily::of))?;
        let fallback = self.0.allows_fallback(&family);
        let mut selected = None;
        let mut priority = None;
        for (entity, parent, entry_kind, id, agent, _, _, _, _, updated, ..) in &self.0.records {
            if id.0 != sid || AgentFamily::of(&agent.0) != family {
                continue;
            }
            let Ok((_, origin, ..)) = self.0.sources.get(parent.parent()) else {
                continue;
            };
            if *origin == Origin::Native && !fallback {
                continue;
            }
            let key = (
                *origin == Origin::Acp,
                entry_kind.0 == kind,
                updated.0,
                entity,
            );
            if priority.is_none_or(|previous| key > previous) {
                priority = Some(key);
                selected = Some(entity);
            }
        }
        self.0.record(selected?)
    }

    fn by_catalog_id(&self, catalog_id: &str) -> Option<Record<'a>> {
        for (_, _, kind, id, ..) in &self.0.records {
            if catalog_id
                .strip_prefix(kind.0.as_str())
                .and_then(|tail| tail.strip_prefix(':'))
                == Some(id.0.as_str())
            {
                return self.get(&kind.0, &id.0);
            }
        }
        None
    }

    fn selected(&self) -> Vec<Entity> {
        let mut selected = HashMap::<(AgentFamily, String), (i64, Entity)>::new();
        for (entity, parent, _, id, agent, _, _, _, _, updated, ..) in &self.0.records {
            let Ok((_, origin, ..)) = self.0.sources.get(parent.parent()) else {
                continue;
            };
            let family = AgentFamily::of(&agent.0);
            if *origin == Origin::Native && !self.0.allows_fallback(&family) {
                continue;
            }
            let key = (family, id.0.clone());
            if selected
                .get(&key)
                .is_none_or(|previous| (updated.0, entity) >= *previous)
            {
                selected.insert(key, (updated.0, entity));
            }
        }
        let mut entries: Vec<_> = selected.into_values().collect();
        entries.sort_by_key(|entry| Reverse(*entry));
        entries.into_iter().map(|(_, entity)| entity).collect()
    }
}

struct ProviderAssociation<'a, 'w, 's> {
    entries: &'a Entries<'w, 's>,
    family: AgentFamily,
}

impl<'a> ProviderAssociation<'a, '_, '_> {
    fn find(&self, resume: &str, name: &str, cwd: &str, created_at: i64) -> Option<Record<'a>> {
        let mut direct = None;
        let mut priority = None;
        for (entity, parent, _, id, entry_agent, _, _, _, _, updated, ..) in &self.entries.records {
            if id.0 != resume || AgentFamily::of(&entry_agent.0) != self.family {
                continue;
            }
            let Ok((_, origin, ..)) = self.entries.sources.get(parent.parent()) else {
                continue;
            };
            let candidate = (*origin == Origin::Acp, updated.0, entity);
            if priority.is_none_or(|previous| candidate > previous) {
                priority = Some(candidate);
                direct = Some(entity);
            }
        }
        if let Some(entity) = direct {
            return self.entries.record(entity);
        }
        let mut fallback = None;
        let mut matches = 0;
        for row in &self.entries.records {
            let Ok((_, origin, ..)) = self.entries.sources.get(row.1.parent()) else {
                continue;
            };
            if *origin != Origin::Native || AgentFamily::of(&row.4.0) != self.family {
                continue;
            }
            if row.3.0 == resume {
                return self.entries.record(row.0);
            }
            if row.7.0.to_string_lossy() != cwd || row.8.0 != created_at {
                continue;
            }
            if row.5.as_str() == name || row.10.0 == name {
                return self.entries.record(row.0);
            }
            matches += 1;
            fallback = Some(row.0);
        }
        (matches == 1).then(|| fallback.and_then(|entity| self.entries.record(entity)))?
    }
}

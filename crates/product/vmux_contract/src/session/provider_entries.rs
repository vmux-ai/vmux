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
            .filter(|r| self.sources.get(r.1.parent()).is_ok_and(|s| *s.1 == origin))
            .filter_map(|r| self.record(r.0))
            .collect()
    }

    pub fn allows_fallback(&self, family: &AgentFamily) -> bool {
        !self.sources.iter().any(|(a, o, c, _)| {
            *o == Origin::Acp
                && AgentFamily::from(a.0.as_str()) == *family
                && *c != Capability::Unsupported
        })
    }

    pub fn loading(&self) -> bool {
        self.discovery.iter().any(|d| !d.complete)
            || self.sources.iter().any(|(_, o, c, _)| {
                *c == Capability::Pending || *o == Origin::Acp && *c == Capability::Unprobed
            })
    }

    pub fn record(&self, entity: Entity) -> Option<Record<'_>> {
        let r = self.records.get(entity).ok()?;
        let (_, _, _, agent_name) = self.sources.get(r.1.parent()).ok()?;
        Some(Record {
            entity: r.0,
            source: r.1.parent(),
            kind: r.2,
            id: r.3,
            agent: r.4,
            name: r.5,
            description: r.6,
            cwd: r.7,
            created_at: r.8,
            updated_at: r.9,
            conversation_title: r.10,
            last_prompt: r.11,
            archived_at: r.12,
            archive_observed_at: r.13,
            agent_name,
        })
    }

    pub fn get(&self, kind: &str, sid: &str) -> Option<Record<'_>> {
        let best = self
            .records
            .iter()
            .filter(|r| r.2.0 == kind && r.3.0 == sid)
            .filter_map(|r| {
                let (_, origin, ..) = self.sources.get(r.1.parent()).ok()?;
                Some(((*origin == Origin::Acp, r.9.0, r.0), r.0))
            })
            .max_by_key(|(key, _)| *key);
        self.record(best?.1)
    }

    pub fn resolve(&self, kind: &str, sid: &str) -> Option<Record<'_>> {
        Option::from(EntrySelection(self, kind, sid))
    }

    pub fn from_catalog(&self, catalog_id: &str) -> Option<Record<'_>> {
        self.records.iter().find_map(|r| {
            let tail = catalog_id.strip_prefix(r.2.0.as_str())?.strip_prefix(':')?;
            (tail == r.3.0).then(|| self.get(&r.2.0, &r.3.0))?
        })
    }

    pub fn selected(&self) -> Vec<Entity> {
        let mut selected = HashMap::<(AgentFamily, String), (i64, Entity)>::new();
        for r in &self.records {
            if let Ok((_, origin, ..)) = self.sources.get(r.1.parent()) {
                let family = AgentFamily::from(r.4.0.as_str());
                if *origin != Origin::Native || self.allows_fallback(&family) {
                    let val = (r.9.0, r.0);
                    selected
                        .entry((family, r.3.0.clone()))
                        .and_modify(|e| *e = (*e).max(val))
                        .or_insert(val);
                }
            }
        }
        let mut entries: Vec<_> = selected.into_values().collect();
        entries.sort_by_key(|entry| Reverse(*entry));
        entries.into_iter().map(|(_, entity)| entity).collect()
    }

    pub fn association(
        &self,
        agent: &str,
        resume: &str,
        name: &str,
        cwd: &str,
        created_at: i64,
    ) -> Option<Record<'_>> {
        let fam = AgentFamily::from(agent);
        Option::from(ProviderAssociation(
            self, fam, resume, name, cwd, created_at,
        ))
    }
}

struct EntrySelection<'a, 'b, 'w, 's>(&'a Entries<'w, 's>, &'b str, &'b str);

impl<'a> From<EntrySelection<'a, '_, '_, '_>> for Option<Record<'a>> {
    fn from(EntrySelection(entries, kind, sid): EntrySelection<'a, '_, '_, '_>) -> Self {
        let family = entries
            .get(kind, sid)
            .map(|r| AgentFamily::from(r.agent.0.as_str()))
            .or_else(|| kind.strip_prefix("acp:").map(AgentFamily::from))?;
        let fallback = entries.allows_fallback(&family);
        let mut best = None;
        for (entity, parent, entry_kind, id, agent, _, _, _, _, updated, ..) in &entries.records {
            if id.0 != sid || AgentFamily::from(agent.0.as_str()) != family {
                continue;
            }
            let Ok((_, origin, ..)) = entries.sources.get(parent.parent()) else {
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
            if best.is_none_or(|(prev, _)| key > prev) {
                best = Some((key, entity));
            }
        }
        entries.record(best?.1)
    }
}

struct ProviderAssociation<'a, 'b, 'w, 's>(
    &'a Entries<'w, 's>,
    AgentFamily,
    &'b str,
    &'b str,
    &'b str,
    i64,
);

impl<'a> From<ProviderAssociation<'a, '_, '_, '_>> for Option<Record<'a>> {
    fn from(
        ProviderAssociation(entries, family, resume, name, cwd, created_at): ProviderAssociation<
            'a,
            '_,
            '_,
            '_,
        >,
    ) -> Self {
        let mut direct = None;
        let mut priority = None;
        for (entity, parent, _, id, entry_agent, _, _, _, _, updated, ..) in &entries.records {
            if id.0 != resume || AgentFamily::from(entry_agent.0.as_str()) != family {
                continue;
            }
            let Ok((_, origin, ..)) = entries.sources.get(parent.parent()) else {
                continue;
            };
            let candidate = (*origin == Origin::Acp, updated.0, entity);
            if priority.is_none_or(|previous| candidate > previous) {
                priority = Some(candidate);
                direct = Some(entity);
            }
        }
        if let Some(entity) = direct {
            return entries.record(entity);
        }
        let mut fallback = None;
        let mut matches = 0;
        for row in &entries.records {
            let Ok((_, origin, ..)) = entries.sources.get(row.1.parent()) else {
                continue;
            };
            if *origin != Origin::Native || AgentFamily::from(row.4.0.as_str()) != family {
                continue;
            }
            if row.3.0 == resume {
                return entries.record(row.0);
            }
            if row.7.0.to_string_lossy() != cwd || row.8.0 != created_at {
                continue;
            }
            if row.5.as_str() == name || row.10.0 == name {
                return entries.record(row.0);
            }
            matches += 1;
            fallback = Some(row.0);
        }
        (matches == 1).then(|| fallback.and_then(|entity| entries.record(entity)))?
    }
}

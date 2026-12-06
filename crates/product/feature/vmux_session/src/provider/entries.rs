use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{ArchivedAt, CreatedAt, Cwd, Description};

use super::{
    ArchiveObservedAt, Capability, ConversationTitle, Discovery, Entry, Generation, LastPrompt,
    Origin, Record, Source,
};
use crate::{AgentFamily, AgentId, ProviderKind, ProviderSessionId, SourceUpdatedAt};

#[derive(SystemParam)]
pub struct Entries<'w, 's> {
    discovery: Query<'w, 's, &'static Discovery>,
    pub(super) sources: Query<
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
    pub(super) records: Query<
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
        let source_removed = self.removed_sources.read().count() > 0;
        let entry_removed = self.removed_entries.read().count() > 0;
        let archive_removed = self.removed_archives.read().count() > 0;
        !self.changes.is_empty() || source_removed || entry_removed || archive_removed
    }

    pub fn from_origin(&self, origin: Origin) -> Vec<Record<'_>> {
        let mut records = Vec::new();
        for (entity, parent, _, _, _, _, _, _, _, _, _, _, _, _) in &self.records {
            if self
                .sources
                .get(parent.parent())
                .is_ok_and(|(_, found, _, _)| *found == origin)
                && let Some(record) = self.record(entity)
            {
                records.push(record);
            }
        }
        records
    }

    pub fn allows_fallback(&self, family: &AgentFamily) -> bool {
        for (agent, origin, capability, _) in &self.sources {
            if *origin == Origin::Acp
                && AgentFamily::of(&agent.0) == *family
                && *capability != Capability::Unsupported
            {
                return false;
            }
        }
        true
    }

    pub fn loading(&self) -> bool {
        self.discovery.iter().any(|discovery| !discovery.complete)
            || self.sources.iter().any(|(_, origin, capability, _)| {
                *capability == Capability::Pending
                    || *origin == Origin::Acp && *capability == Capability::Unprobed
            })
    }

    pub fn record(&self, entity: Entity) -> Option<Record<'_>> {
        let (
            entity,
            parent,
            kind,
            id,
            agent,
            name,
            description,
            cwd,
            created_at,
            updated_at,
            conversation_title,
            last_prompt,
            archived_at,
            archive_observed_at,
        ) = self.records.get(entity).ok()?;
        let (_, _, _, agent_name) = self.sources.get(parent.parent()).ok()?;
        Some(Record {
            entity,
            source: parent.parent(),
            kind,
            id,
            agent,
            name,
            description,
            cwd,
            created_at,
            updated_at,
            conversation_title,
            last_prompt,
            archived_at,
            archive_observed_at,
            agent_name,
        })
    }

    pub fn get(&self, kind: &str, sid: &str) -> Option<Record<'_>> {
        let mut selected = None;
        let mut priority = None;
        for (entity, parent, entry_kind, id, _, _, _, _, _, updated, _, _, _, _) in &self.records {
            if entry_kind.0 != kind || id.0 != sid {
                continue;
            }
            let Ok((_, origin, _, _)) = self.sources.get(parent.parent()) else {
                continue;
            };
            let key = (*origin == Origin::Acp, updated.0, entity);
            if priority.is_none_or(|previous| key > previous) {
                priority = Some(key);
                selected = Some(entity);
            }
        }
        self.record(selected?)
    }
}

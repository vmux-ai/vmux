use std::collections::HashMap;

use bevy_ecs::prelude::Entity;

use super::{Entries, Origin, Record};
use crate::AgentFamily;

impl Entries<'_, '_> {
    pub fn from_catalog(&self, catalog_id: &str) -> Option<Record<'_>> {
        for (_, _, kind, id, _, _, _, _, _, _, _, _, _, _) in &self.records {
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

    pub fn resolve(&self, kind: &str, sid: &str) -> Option<Record<'_>> {
        let exact = self.get(kind, sid);
        let family = if let Some(record) = exact.as_ref() {
            AgentFamily::of(&record.agent.0)
        } else {
            AgentFamily::of(kind.strip_prefix("acp:")?)
        };
        let fallback = self.allows_fallback(&family);
        let mut selected = None;
        let mut priority = None;
        for (entity, parent, entry_kind, id, agent, _, _, _, _, updated, _, _, _, _) in
            &self.records
        {
            if id.0 != sid || AgentFamily::of(&agent.0) != family {
                continue;
            }
            let Ok((_, origin, _, _)) = self.sources.get(parent.parent()) else {
                continue;
            };
            if *origin == Origin::Native && !fallback {
                continue;
            }
            let candidate = (
                *origin == Origin::Acp,
                entry_kind.0 == kind,
                updated.0,
                entity,
            );
            if priority.is_none_or(|previous| candidate > previous) {
                priority = Some(candidate);
                selected = Some(entity);
            }
        }
        self.record(selected?)
    }

    pub fn selected(&self) -> Vec<Entity> {
        let mut selected = HashMap::<(AgentFamily, String), (i64, Entity)>::new();
        for (entity, parent, _, id, agent, _, _, _, _, updated, _, _, _, _) in &self.records {
            let Ok((_, origin, _, _)) = self.sources.get(parent.parent()) else {
                continue;
            };
            let family = AgentFamily::of(&agent.0);
            if *origin == Origin::Native && !self.allows_fallback(&family) {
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
        let mut entries = Vec::with_capacity(selected.len());
        for (_, entry) in selected {
            entries.push(entry);
        }
        entries.sort_by_key(|entry| std::cmp::Reverse(*entry));
        entries.into_iter().map(|(_, entity)| entity).collect()
    }
}

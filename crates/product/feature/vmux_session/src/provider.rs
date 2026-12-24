use bevy_app::{App, Plugin as BevyPlugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::SessionSet;

pub use entries::Entries;
pub(crate) use import::ImportLeases;
use import::ImportPlugin;
use ingest::IngestPlugin;
#[cfg(feature = "app")]
pub use types::NativeContext;
pub use types::{
    ArchiveObservedAt, ArchiveRead, ArchiveWrite, ArchiveWritten, ArchiveWrittenAt,
    ArchivesReceived, Capability, ConversationTitle, Destination, DestinationOps, Discovery, Entry,
    Generation, Import, ImportRequested, Imported, LastPrompt, Opened, Opening, Origin, Prepared,
    Read, Ready, Received, Record, Source, Started,
};

use crate::AgentFamily;

mod entries;
mod import;
mod ingest;
mod lookup;
#[cfg(test)]
mod tests;
mod types;

pub struct ProviderPlugin;

impl BevyPlugin for ProviderPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (SessionSet::CatalogPrepared, SessionSet::CatalogReady).chain(),
        )
        .configure_sets(
            Update,
            (
                Prepared.in_set(SessionSet::CatalogPrepared),
                Ready.in_set(SessionSet::CatalogReady),
            ),
        )
        .configure_sets(
            Update,
            (IngestSet, ImportSet)
                .chain()
                .in_set(Ready)
                .after(SessionSet::CatalogPrepared)
                .before(crate::mutation::ReceiveSet),
        )
        .add_plugins((IngestPlugin, ImportPlugin));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct IngestSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct ImportSet;

impl Entries<'_, '_> {
    pub fn association(
        &self,
        agent: &str,
        resume: &str,
        name: &str,
        cwd: &str,
        created_at: i64,
    ) -> Option<Record<'_>> {
        let family = AgentFamily::of(agent);
        let mut direct = None;
        let mut priority = None;
        for (entity, parent, _, id, entry_agent, _, _, _, _, updated, _, _, _, _) in &self.records {
            if id.0 != resume || AgentFamily::of(&entry_agent.0) != family {
                continue;
            }
            let Ok((_, origin, _, _)) = self.sources.get(parent.parent()) else {
                continue;
            };
            let candidate = (*origin == Origin::Acp, updated.0, entity);
            if priority.is_none_or(|previous| candidate > previous) {
                priority = Some(candidate);
                direct = Some(entity);
            }
        }
        if let Some(entity) = direct {
            return self.record(entity);
        }
        let mut fallback = None;
        let mut matches = 0;
        for (
            entity,
            parent,
            _,
            id,
            entry_agent,
            entry_name,
            _,
            entry_cwd,
            entry_created,
            _,
            title,
            _,
            _,
            _,
        ) in &self.records
        {
            let Ok((_, origin, _, _)) = self.sources.get(parent.parent()) else {
                continue;
            };
            if *origin != Origin::Native || AgentFamily::of(&entry_agent.0) != family {
                continue;
            }
            if id.0 == resume {
                return self.record(entity);
            }
            if entry_cwd.0.to_string_lossy() != cwd || entry_created.0 != created_at {
                continue;
            }
            if entry_name.as_str() == name || title.0 == name {
                return self.record(entity);
            }
            matches += 1;
            fallback = Some(entity);
        }
        if matches == 1 {
            self.record(fallback?)
        } else {
            None
        }
    }
}

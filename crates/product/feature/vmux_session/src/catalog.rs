#[cfg(all(host, feature = "app"))]
use bevy_ecs::prelude::*;
#[cfg(all(host, feature = "app"))]
use bevy_ecs::system::SystemParam;
#[cfg(all(host, feature = "app"))]
use std::collections::{HashMap, HashSet};
#[cfg(all(host, feature = "app"))]
use vmux_contract::Terminal;
#[cfg(all(host, feature = "app"))]
use vmux_ecs::{ArchivedAt, CreatedAt, Cwd, Description, LastActivatedAt, Order};

#[cfg(all(host, feature = "app"))]
use changes::{DetailRemovals, QueryUpdates, SessionRemovals, StageProviderRemovals};
#[cfg(all(host, feature = "app"))]
use summary::ConversationPreview;
pub use summary::{
    ArchiveState, CatalogSnapshot, ProviderSession, SessionAge, SessionSummary,
    SessionSummaryProjection, StageSummary,
};

#[cfg(all(host, feature = "app"))]
use crate::model::{ArchiveWrites, ProviderSessionKey, ProviderSessionTombstones, SourceUpdatedAt};
#[cfg(all(host, feature = "app"))]
use crate::{
    AgentConversationTitle, AgentFamily, AgentId, ProviderArchive, ProviderKind, ProviderSessionId,
    ProviderStage, RunState, Session, SessionDuplicate, SessionId, Stage, StageChangedAt,
    StageDefinition, StageId, Transcripts,
};

#[cfg(all(host, feature = "app"))]
mod changes;
mod summary;
#[cfg(all(test, host, feature = "app"))]
mod tests;

#[cfg(all(host, feature = "app"))]
#[derive(SystemParam)]
pub(crate) struct CatalogSources<'w, 's> {
    sessions: Query<
        'w,
        's,
        (
            Entity,
            &'static SessionId,
            &'static Name,
            &'static Description,
            &'static Cwd,
            &'static Stage,
            &'static CreatedAt,
            &'static LastActivatedAt,
            &'static StageChangedAt,
            Option<&'static ArchivedAt>,
            Option<&'static AgentId>,
            Option<&'static vmux_contract::team::Profile>,
            Option<&'static RunState>,
            (
                Option<&'static AgentConversationTitle>,
                Option<&'static vmux_api::session::PlanSummary>,
            ),
        ),
        (With<Session>, Without<SessionDuplicate>),
    >,
    linked_sessions: Query<
        'w,
        's,
        (Entity, &'static ProviderKind, &'static ProviderSessionId),
        (With<Session>, Without<SessionDuplicate>),
    >,
    stages: Query<
        'w,
        's,
        (
            &'static StageId,
            &'static Name,
            &'static Order,
            Has<Terminal>,
        ),
        With<StageDefinition>,
    >,
    providers: crate::provider::Entries<'w, 's>,
    operations: ArchiveWrites<'w, 's>,
    provider_stages: Query<
        'w,
        's,
        (
            &'static ProviderKind,
            &'static ProviderSessionId,
            &'static Stage,
            &'static StageChangedAt,
            &'static SourceUpdatedAt,
        ),
        With<ProviderStage>,
    >,
    provider_archives: Query<
        'w,
        's,
        (
            &'static ProviderKind,
            &'static ProviderSessionId,
            &'static SourceUpdatedAt,
            Option<&'static ArchivedAt>,
        ),
        With<ProviderArchive>,
    >,
    tombstones: ProviderSessionTombstones<'w, 's>,
    transcripts: Transcripts<'w, 's>,
}

#[cfg(all(host, feature = "app"))]
#[derive(SystemParam)]
pub struct SessionCatalog<'w, 's> {
    sources: CatalogSources<'w, 's>,
    updated: QueryUpdates<'w, 's>,
    removed_sessions: SessionRemovals<'w, 's>,
    removed_details: DetailRemovals<'w, 's>,
    removed_stage_providers: StageProviderRemovals<'w, 's>,
}

#[cfg(all(host, feature = "app"))]
impl SessionCatalog<'_, '_> {
    pub fn is_changed(&mut self) -> bool {
        let providers = self.sources.providers.is_changed();
        let operations = self.sources.operations.is_changed();
        let tombstones = self.sources.tombstones.is_changed();
        let updated = self.updated.any();
        let sessions = self.removed_sessions.any();
        let details = self.removed_details.any();
        let stage_providers = self.removed_stage_providers.any();
        providers || operations || tombstones || updated || sessions || details || stage_providers
    }

    pub fn snapshot(&self) -> CatalogSnapshot {
        self.sources.snapshot()
    }

    pub fn loading(&self) -> bool {
        self.sources.loading()
    }
}

#[cfg(all(host, feature = "app"))]
impl CatalogSources<'_, '_> {
    pub(crate) fn snapshot(&self) -> CatalogSnapshot {
        self.view_snapshot(&HashSet::new())
    }

    pub(crate) fn view_snapshot(&self, retained: &HashSet<Entity>) -> CatalogSnapshot {
        let mut next = self.stages();
        let linked = self
            .linked_sessions
            .iter()
            .map(|(entity, kind, id)| (entity, ProviderSessionKey::from_components(kind, id)))
            .collect::<HashMap<_, _>>();
        next.sessions = self.local_rows(&linked);
        next.sessions
            .extend(self.provider_rows(&next.stages, &linked, retained));
        let mut managed = HashSet::new();
        for row in &next.sessions {
            if row.managed && !row.provider_sid.is_empty() {
                managed.insert((
                    AgentFamily::of(row.provider_kind.trim_start_matches("acp:")),
                    row.provider_sid.clone(),
                ));
            }
        }
        next.sessions.retain(|row| {
            row.managed || !managed.contains(&(AgentFamily::of(&row.agent), row.sid.clone()))
        });
        next.sessions
            .sort_by_key(|session| std::cmp::Reverse(session.last_activated_at));
        next
    }

    pub(crate) fn target(&self, id: &str) -> Option<Entity> {
        for (entity, session, ..) in &self.sessions {
            if session.0 == id {
                return Some(entity);
            }
        }
        self.providers.from_catalog(id).map(|record| record.entity)
    }

    pub(crate) fn display_target(&self, id: &str, retained: Option<Entity>) -> Option<Entity> {
        if let Some(target) = self.target(id)
            && self.id(target).as_deref() == Some(id)
        {
            return Some(target);
        }
        let target = retained?;
        if self.id(target).as_deref() == Some(id) {
            return Some(target);
        }
        None
    }

    pub(crate) fn id(&self, entity: Entity) -> Option<String> {
        if let Ok((_, id, ..)) = self.sessions.get(entity) {
            return Some(id.0.clone());
        }
        let record = self.providers.record(entity)?;
        Some(format!("{}:{}", record.kind.0, record.id.0))
    }

    pub(crate) fn loading(&self) -> bool {
        self.providers.loading()
    }

    pub(crate) fn native_archive(&self, kind: &ProviderKind, id: &ProviderSessionId) -> bool {
        self.providers
            .get(&kind.0, &id.0)
            .is_some_and(|record| record.archive_observed_at.is_some())
    }

    fn stages(&self) -> CatalogSnapshot {
        let mut next = CatalogSnapshot::default();
        for (id, name, order, terminal) in &self.stages {
            next.stages.push(StageSummary {
                id: id.0.clone(),
                name: name.as_str().to_string(),
                order: order.0,
                terminal,
            });
        }
        next.stages.sort_by_key(|stage| stage.order);
        next
    }

    fn local_rows(
        &self,
        linked_sessions: &HashMap<Entity, ProviderSessionKey>,
    ) -> Vec<SessionSummary> {
        let mut rows = Vec::new();
        for (
            entity,
            id,
            name,
            description,
            cwd,
            stage,
            created_at,
            last_activated_at,
            stage_changed_at,
            archived_at,
            agent,
            profile,
            runtime,
            (conversation_title, plan_summary),
        ) in &self.sessions
        {
            let conversation = self.transcripts.read(entity, |transcript| {
                ConversationPreview::from(conversation_title, &transcript.messages)
            });
            let agent_name = agent
                .map(|agent| {
                    let fallback = profile
                        .map(|profile| profile.name.as_str())
                        .unwrap_or(agent.0.as_str());
                    AgentFamily::of(&agent.0).name(fallback)
                })
                .unwrap_or_default();
            let archived_at = linked_sessions
                .get(&entity)
                .and_then(|key| self.operations.archived_at(key))
                .unwrap_or_else(|| archived_at.map_or(0, |value| value.0));
            let linked = linked_sessions.get(&entity);
            rows.push(SessionSummary {
                id: id.0.clone(),
                kind: "session".to_string(),
                sid: id.0.clone(),
                provider_kind: linked.map(|key| key.kind.0.clone()).unwrap_or_default(),
                provider_sid: linked.map(|key| key.id.0.clone()).unwrap_or_default(),
                managed: true,
                name: name.as_str().to_string(),
                description: description.0.clone(),
                cwd: cwd.0.to_string_lossy().into_owned(),
                stage: stage.0.0.clone(),
                created_at: created_at.0,
                last_activated_at: last_activated_at.0,
                stage_changed_at: stage_changed_at.0,
                archived_at,
                agent: agent.map(|agent| agent.0.clone()).unwrap_or_default(),
                agent_name,
                agent_icon: profile
                    .and_then(|profile| profile.icon.clone())
                    .unwrap_or_default(),
                agent_color: profile
                    .map(|profile| profile.avatar.color.clone())
                    .unwrap_or_default(),
                runtime: runtime.map_or("inactive", AsRef::as_ref).into(),
                conversation_title: conversation.title,
                last_prompt: conversation.last_prompt,
                last_message: conversation.last_message,
                plan_summary: plan_summary.cloned(),
            });
        }
        rows
    }

    fn provider_rows(
        &self,
        stages: &[StageSummary],
        linked_sessions: &HashMap<Entity, ProviderSessionKey>,
        retained: &HashSet<Entity>,
    ) -> Vec<SessionSummary> {
        let default_stage = stages
            .iter()
            .find(|stage| !stage.terminal)
            .map(|stage| stage.id.clone())
            .unwrap_or_default();
        let mut linked_families = HashSet::new();
        for key in linked_sessions.values() {
            let family = AgentFamily::of(key.kind.0.strip_prefix("acp:").unwrap_or(&key.kind.0));
            linked_families.insert((family, key.id.0.clone()));
        }
        let provider_stages = self
            .provider_stages
            .iter()
            .map(|(kind, id, stage, changed_at, source_updated_at)| {
                (
                    ProviderSessionKey::from_components(kind, id),
                    (stage.0.0.clone(), changed_at.0, source_updated_at.0),
                )
            })
            .collect::<HashMap<_, _>>();
        let provider_archives = self
            .provider_archives
            .iter()
            .map(|(kind, id, source_updated_at, archived_at)| {
                (
                    ProviderSessionKey::from_components(kind, id),
                    (
                        source_updated_at.0,
                        archived_at.map(|archived_at| archived_at.0),
                    ),
                )
            })
            .collect::<HashMap<_, _>>();
        let mut rows = Vec::new();
        let mut selected = self.providers.selected();
        let mut previews = HashSet::new();
        if self.providers.loading() {
            for entity in retained {
                if !selected.contains(entity) && self.providers.record(*entity).is_some() {
                    selected.push(*entity);
                    previews.insert(*entity);
                }
            }
        }
        let unlinked = HashSet::new();
        for entity in selected {
            let Some(session) = self.providers.record(entity) else {
                continue;
            };
            if let Some(row) = self.provider_row(
                session,
                &default_stage,
                if previews.contains(&entity) {
                    &unlinked
                } else {
                    &linked_families
                },
                &provider_stages,
                &provider_archives,
            ) {
                rows.push(row);
            }
        }
        rows
    }

    fn provider_row(
        &self,
        session: crate::provider::Record<'_>,
        default_stage: &str,
        linked_families: &HashSet<(AgentFamily, String)>,
        provider_stages: &HashMap<ProviderSessionKey, (String, i64, i64)>,
        provider_archives: &HashMap<ProviderSessionKey, (i64, Option<i64>)>,
    ) -> Option<SessionSummary> {
        let archive = session
            .archive_observed_at
            .map(|at| match session.archived_at {
                Some(_) => ArchiveState::Archived(at.0),
                None => ArchiveState::Active(at.0),
            });
        let key = ProviderSessionKey::new(session.kind.clone(), session.id.clone());
        let family = AgentFamily::of(&session.agent.0);
        if self.tombstones.contains_family(&family, &session.id.0)
            || linked_families.contains(&(family, session.id.0.clone()))
        {
            return None;
        }
        let provider_updated_at = session.source_updated_at();
        let stage_override = provider_stages.get(&key).filter(|(_, changed, updated)| {
            let effective = if *updated == 0 { *changed } else { *updated };
            effective >= provider_updated_at
        });
        let stage = stage_override
            .map(|(stage, _, _)| stage.clone())
            .unwrap_or_else(|| default_stage.to_string());
        let stage_changed_at = stage_override
            .map(|(_, changed_at, _)| *changed_at)
            .unwrap_or(provider_updated_at);
        let archive_override = provider_archives
            .get(&key)
            .filter(|(source_updated_at, _)| {
                archive.is_none()
                    || *source_updated_at
                        >= archive.map(ArchiveState::updated_at).unwrap_or_default()
            });
        let archived_at = if let Some(pending) = self.operations.archived_at(&key) {
            pending
        } else if let Some((_, archived_at)) = archive_override {
            archived_at.unwrap_or_default()
        } else {
            match archive {
                Some(ArchiveState::Archived(at)) if at > 0 => at,
                Some(ArchiveState::Archived(_)) => session.updated_at.0,
                Some(ArchiveState::Active(_)) | None => 0,
            }
        };
        Some(SessionSummary {
            id: format!("{}:{}", session.kind.0, session.id.0),
            kind: session.kind.0.clone(),
            sid: session.id.0.clone(),
            provider_kind: session.kind.0.clone(),
            provider_sid: session.id.0.clone(),
            managed: false,
            name: session.name.as_str().to_string(),
            description: session.description.0.clone(),
            cwd: session.cwd.0.to_string_lossy().into_owned(),
            stage,
            created_at: session.created_at.0,
            last_activated_at: session.updated_at.0,
            stage_changed_at,
            archived_at,
            agent: session.agent.0.clone(),
            agent_name: AgentFamily::of(&session.agent.0)
                .name(session.agent_name.map_or("", Name::as_str)),
            runtime: "inactive".to_string(),
            conversation_title: session.conversation_title.0.clone(),
            last_prompt: session.last_prompt.0.clone(),
            ..Default::default()
        })
    }
}

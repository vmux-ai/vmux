use std::collections::{HashMap, HashSet};
use std::path::Path;

use super::{ArchivedGroups, CatalogGroups, ManagerFilterOps};
use crate::CatalogSnapshot;
use crate::event::SessionRepositories;
use crate::manager::{ManagerPresentation, SessionFilter, StageGroup, UpdatedComparison};

impl<'a> TryFrom<ManagerFilterOps<'a>> for &'a str {
    type Error = ();

    fn try_from(filters: ManagerFilterOps<'a>) -> Result<Self, Self::Error> {
        filters
            .0
            .iter()
            .find_map(|f| match f {
                SessionFilter::Stage(id) => Some(id.as_str()),
                _ => None,
            })
            .ok_or(())
    }
}

impl From<ManagerFilterOps<'_>> for bool {
    fn from(filters: ManagerFilterOps<'_>) -> Self {
        filters
            .0
            .iter()
            .any(|f| matches!(f, SessionFilter::Archived))
    }
}

pub(crate) struct InboxGroups<'a>(pub(crate) &'a [StageGroup]);

impl From<InboxGroups<'_>> for Vec<StageGroup> {
    fn from(input: InboxGroups<'_>) -> Self {
        input
            .0
            .iter()
            .filter(|g| !g.stage.terminal)
            .cloned()
            .collect()
    }
}

pub(crate) struct FilteredGroups<'a> {
    pub(crate) groups: &'a [StageGroup],
    pub(crate) filters: &'a [SessionFilter],
    pub(crate) repositories: &'a SessionRepositories,
}

impl From<FilteredGroups<'_>> for Vec<StageGroup> {
    fn from(input: FilteredGroups<'_>) -> Self {
        let selected_stage = <&str>::try_from(ManagerFilterOps(input.filters)).ok();
        let mut filtered = Self::new();
        for group in input.groups {
            if input.filters.contains(&SessionFilter::Current)
                && (group.stage.terminal || group.stage.id == "stale")
            {
                continue;
            }
            if selected_stage.is_some_and(|stage| stage != group.stage.id.as_str()) {
                continue;
            }
            let mut group = group.clone();
            group.sessions.retain(|session| {
                input.filters.iter().all(|filter| match filter {
                    SessionFilter::Current | SessionFilter::Stage(_) | SessionFilter::Archived => {
                        true
                    }
                    SessionFilter::Agent(agent) => {
                        let session_agent = if session.agent_name.is_empty() {
                            session.agent.as_str()
                        } else {
                            session.agent_name.as_str()
                        };
                        session_agent == agent.as_str()
                    }
                    SessionFilter::Project(project) => {
                        if project.starts_with('/') && Path::new(&session.cwd).starts_with(project)
                        {
                            return true;
                        }
                        input
                            .repositories
                            .sessions
                            .iter()
                            .find(|r| r.id == session.id)
                            .is_some_and(|r| r.project == *project || r.project_url == *project)
                    }
                    SessionFilter::Updated(u) => match u.comparison {
                        UpdatedComparison::Before | UpdatedComparison::OnOrBefore => {
                            session.last_activated_at < u.threshold
                        }
                        _ => session.last_activated_at >= u.threshold,
                    },
                })
            });
            filtered.push(group);
        }
        filtered
    }
}

pub(super) struct ManagerProjection<'a> {
    pub(super) filters: ManagerFilterOps<'a>,
    pub(super) snapshot: CatalogSnapshot,
    pub(super) repositories: SessionRepositories,
    pub(super) query: &'a str,
    pub(super) grid: bool,
    pub(super) leaving: &'a HashSet<String>,
}

impl From<ManagerProjection<'_>> for ManagerPresentation {
    fn from(input: ManagerProjection<'_>) -> Self {
        let filters = input.filters.0;
        let selected_archived = bool::from(input.filters);
        let filter_requested = input.query.starts_with('#');
        let filter_needle = input
            .query
            .strip_prefix('#')
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_default();
        let search = if filter_requested {
            String::new()
        } else {
            input.query.trim().to_ascii_lowercase()
        };
        let mut active = Vec::new();
        let mut archived = Vec::new();
        for session in &input.snapshot.sessions {
            if session.archived_at > 0 {
                archived.push(session.clone());
                if !selected_archived && input.leaving.contains(&session.id) {
                    active.push(session.clone());
                }
            } else {
                active.push(session.clone());
                if selected_archived && input.leaving.contains(&session.id) {
                    archived.push(session.clone());
                }
            }
        }
        let category_groups = Vec::from(CatalogGroups {
            stages: &input.snapshot.stages,
            sessions: &active,
            search: &search,
        });
        let selected_stage = <&str>::try_from(input.filters).ok();
        let mut groups = if selected_archived {
            let archived_groups = Vec::from(ArchivedGroups {
                sessions: &archived,
                search: &search,
            });
            Vec::from(FilteredGroups {
                groups: &archived_groups,
                filters,
                repositories: &input.repositories,
            })
        } else {
            let groups = Vec::from(FilteredGroups {
                groups: &category_groups,
                filters,
                repositories: &input.repositories,
            });
            if selected_stage.is_none() {
                Vec::from(InboxGroups(&groups))
            } else {
                groups
            }
        };
        if input.grid {
            groups.sort_by_key(|group| match group.stage.id.as_str() {
                "stale" => (0, 0),
                _ => (1, group.stage.order),
            });
        }
        let visible_ids: HashSet<_> = groups
            .iter()
            .flat_map(|g| g.sessions.iter().map(|s| s.id.clone()))
            .collect();
        let mut project_counts = HashMap::<String, usize>::new();
        for s in &input.snapshot.sessions {
            if let Some(repo) = input.repositories.sessions.iter().find(|r| r.id == s.id)
                && !repo.project.is_empty()
            {
                *project_counts.entry(repo.project.clone()).or_default() += 1;
            }
        }
        let mut project_options: Vec<_> = project_counts.into_iter().collect();
        project_options.sort_by_key(|left| left.0.to_lowercase());
        Self {
            query: input.query.to_string(),
            filters: filters.to_vec(),
            grid: input.grid,
            selected_stage: selected_stage.map(str::to_string),
            selected_archived,
            archived_count: archived.len(),
            filter_requested,
            filter_needle,
            visible_sessions: !visible_ids.is_empty(),
            visible_ids,
            project_options,
            snapshot: input.snapshot,
            repositories: input.repositories,
            category_groups,
            groups,
            ..Default::default()
        }
    }
}

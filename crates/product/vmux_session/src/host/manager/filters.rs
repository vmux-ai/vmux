use std::path::Path;

use super::ManagerFilterOps;
use crate::event::SessionRepositories;
use crate::manager::{SessionFilter, StageGroup, UpdatedComparison};

impl ManagerFilterOps<'_> {
    pub(super) fn stage(filters: &[SessionFilter]) -> Option<&str> {
        filters.iter().find_map(|f| match f {
            SessionFilter::Stage(id) => Some(id.as_str()),
            _ => None,
        })
    }

    pub(super) fn archived_selected(filters: &[SessionFilter]) -> bool {
        filters.iter().any(|f| matches!(f, SessionFilter::Archived))
    }

    pub(crate) fn inbox(groups: &[StageGroup]) -> Vec<StageGroup> {
        groups
            .iter()
            .filter(|g| !g.stage.terminal)
            .cloned()
            .collect()
    }

    pub(crate) fn filtered(
        groups: &[StageGroup],
        filters: &[SessionFilter],
        repositories: &SessionRepositories,
    ) -> Vec<StageGroup> {
        let selected_stage = Self::stage(filters);
        let mut filtered = Vec::new();
        for group in groups {
            if filters.contains(&SessionFilter::Current)
                && (group.stage.terminal || group.stage.id == "stale")
            {
                continue;
            }
            if selected_stage.is_some_and(|stage| stage != group.stage.id.as_str()) {
                continue;
            }
            let mut group = group.clone();
            group.sessions.retain(|session| {
                filters.iter().all(|filter| match filter {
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
                        repositories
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

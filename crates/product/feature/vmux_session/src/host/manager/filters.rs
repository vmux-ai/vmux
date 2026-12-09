use super::ManagerFilterOps;
use crate::SessionSummary;
use crate::event::SessionRepositories;
use crate::manager::{SessionFilter, StageGroup};

impl ManagerFilterOps<'_> {
    pub(super) fn stage(filters: &[SessionFilter]) -> Option<&str> {
        filters.iter().find_map(|filter| match filter {
            SessionFilter::Stage(id) => Some(id.as_str()),
            SessionFilter::Current
            | SessionFilter::Archived
            | SessionFilter::Agent(_)
            | SessionFilter::Project(_)
            | SessionFilter::Updated(_) => None,
        })
    }

    pub(super) fn archived_selected(filters: &[SessionFilter]) -> bool {
        filters
            .iter()
            .any(|filter| matches!(filter, SessionFilter::Archived))
    }

    fn matches(
        filter: &SessionFilter,
        session: &SessionSummary,
        repositories: &SessionRepositories,
    ) -> bool {
        match filter {
            SessionFilter::Current | SessionFilter::Stage(_) | SessionFilter::Archived => true,
            SessionFilter::Agent(agent) => Self::agent(session) == *agent,
            SessionFilter::Project(project) => {
                if project.starts_with('/')
                    && std::path::Path::new(&session.cwd).starts_with(project)
                {
                    return true;
                }
                crate::event::SessionRepositoriesOps(repositories)
                    .get(&session.id)
                    .is_some_and(|repository| {
                        repository.project == *project || repository.project_url == *project
                    })
            }
            SessionFilter::Updated(updated) => {
                crate::manager::UpdatedFilterOps(updated).matches(session.last_activated_at)
            }
        }
    }

    fn agent(session: &SessionSummary) -> String {
        if session.agent_name.is_empty() {
            session.agent.clone()
        } else {
            session.agent_name.clone()
        }
    }

    pub(crate) fn inbox(groups: &[StageGroup]) -> Vec<StageGroup> {
        groups
            .iter()
            .filter(|group| !group.stage.terminal)
            .cloned()
            .collect()
    }

    pub(crate) fn filtered(
        groups: &[StageGroup],
        filters: &[SessionFilter],
        repositories: &SessionRepositories,
    ) -> Vec<StageGroup> {
        let selected_stage = filters.iter().find_map(|filter| match filter {
            SessionFilter::Stage(id) => Some(id.as_str()),
            SessionFilter::Current
            | SessionFilter::Archived
            | SessionFilter::Agent(_)
            | SessionFilter::Project(_)
            | SessionFilter::Updated(_) => None,
        });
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
                filters
                    .iter()
                    .all(|filter| Self::matches(filter, session, repositories))
            });
            filtered.push(group);
        }
        filtered
    }
}

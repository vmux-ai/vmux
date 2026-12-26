use std::collections::HashMap;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_ecs::system::SystemParam;
use vmux_ecs::Order;

use super::super::catalog::SessionManagerView;
use super::projection::Membership;
use super::{
    AgentFilter, ArchivedFilter, CurrentFilter, Filter, ManagerDisplayMode, ManagerFilterOps,
    ManagerQuery, Project, ProjectFilter, Selected, StageFilter,
};
use crate::SessionSummary;
use crate::event::{
    ManagerCategorySelected, ManagerDateFilterAdded, ManagerFilterAdded, ManagerFilterRemoved,
    ManagerModeChanged, ManagerQueryChanged, ManagerSelectionChanged, ManagerSelectionCleared,
    ManagerWithinFilterAdded, SessionRepositories,
};
use crate::manager::{SessionFilter, UpdatedFilter};

pub(super) struct InputPlugin;

impl Plugin for InputPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(query)
            .add_observer(add_filter)
            .add_observer(remove_filter)
            .add_observer(category)
            .add_observer(mode)
            .add_observer(select)
            .add_observer(clear)
            .add_observer(date)
            .add_observer(within);
    }
}

impl ManagerFilterOps<'_> {
    pub(super) fn agents(sessions: &[SessionSummary]) -> Vec<(String, usize)> {
        let mut agents = HashMap::<String, usize>::new();
        for session in sessions {
            let agent = if session.agent_name.is_empty() {
                session.agent.clone()
            } else {
                session.agent_name.clone()
            };
            if !agent.is_empty() {
                *agents.entry(agent).or_default() += 1;
            }
        }
        let mut agents = agents.into_iter().collect::<Vec<_>>();
        agents.sort_by_key(|left| left.0.to_lowercase());
        agents
    }

    pub(super) fn projects(
        sessions: &[SessionSummary],
        repositories: &SessionRepositories,
    ) -> Vec<(String, usize)> {
        let mut projects = HashMap::<String, usize>::new();
        for session in sessions {
            if let Some(repo) = repositories.sessions.iter().find(|r| r.id == session.id)
                && !repo.project.is_empty()
            {
                *projects.entry(repo.project.clone()).or_default() += 1;
            }
        }
        let mut projects = projects.into_iter().collect::<Vec<_>>();
        projects.sort_by_key(|left| left.0.to_lowercase());
        projects
    }
}

fn query(
    event: On<vmux_ecs::UiEvent<ManagerQueryChanged>>,
    mut queries: Query<&mut ManagerQuery, With<SessionManagerView>>,
    mut commands: Commands,
) {
    let Ok(mut query) = queries.get_mut(event.page) else {
        return;
    };
    query.0.clone_from(&event.payload.query);
    commands.trigger(Project { entity: event.page });
}

fn add_filter(
    event: On<vmux_ecs::UiEvent<ManagerFilterAdded>>,
    views: Query<(), With<SessionManagerView>>,
    mut filters: FilterStore,
) {
    if !views.contains(event.page) || matches!(event.payload.filter, SessionFilter::Updated(_)) {
        return;
    }
    let previous = filters.matching(event.page, &event.payload.filter);
    let order = previous
        .first()
        .map(|(_, order)| *order)
        .unwrap_or_else(|| filters.next_order(event.page));
    for (entity, _) in previous {
        filters.commands.entity(entity).despawn();
    }
    let mut filter = filters
        .commands
        .spawn((Filter, ChildOf(event.page), Order(order)));
    match &event.payload.filter {
        SessionFilter::Current => {
            filter.insert(CurrentFilter);
        }
        SessionFilter::Archived => {
            filter.insert(ArchivedFilter);
        }
        SessionFilter::Stage(stage) => {
            filter.insert(StageFilter(crate::StageId(stage.clone())));
        }
        SessionFilter::Agent(agent) => {
            filter.insert(AgentFilter(agent.clone()));
        }
        SessionFilter::Project(project) => {
            filter.insert(ProjectFilter(project.clone()));
        }
        SessionFilter::Updated(_) => return,
    }
    filters.commands.trigger(Project { entity: event.page });
}

fn remove_filter(event: On<vmux_ecs::UiEvent<ManagerFilterRemoved>>, mut filters: FilterStore) {
    let Some(entity) = Entity::try_from_bits(event.payload.id) else {
        return;
    };
    let Ok(record) = filters.records.get(entity) else {
        return;
    };
    if record.parent.parent() != event.page {
        return;
    }
    filters.commands.entity(entity).despawn();
    filters.commands.trigger(Project { entity: event.page });
}

fn category(
    event: On<vmux_ecs::UiEvent<ManagerCategorySelected>>,
    mut queries: Query<&mut ManagerQuery, With<SessionManagerView>>,
    mut filters: FilterStore,
) {
    let Ok(mut query) = queries.get_mut(event.page) else {
        return;
    };
    query.0.clear();
    for (entity, _) in filters.matching(event.page, &SessionFilter::Current) {
        filters.commands.entity(entity).despawn();
    }
    if event.payload.archived {
        filters
            .commands
            .spawn((Filter, ChildOf(event.page), Order(0), ArchivedFilter));
    } else if let Some(stage) = &event.payload.stage {
        filters.commands.spawn((
            Filter,
            ChildOf(event.page),
            Order(0),
            StageFilter(crate::StageId(stage.clone())),
        ));
    }
    filters.commands.trigger(Project { entity: event.page });
}

fn mode(
    event: On<vmux_ecs::UiEvent<ManagerModeChanged>>,
    mut modes: Query<&mut ManagerDisplayMode, With<SessionManagerView>>,
    mut commands: Commands,
) {
    let Ok(mut mode) = modes.get_mut(event.page) else {
        return;
    };
    mode.0 = event.payload.grid;
    commands.trigger(Project { entity: event.page });
}

fn select(
    event: On<vmux_ecs::UiEvent<ManagerSelectionChanged>>,
    members: Query<(Entity, &ChildOf, &Membership), With<Membership>>,
    sources: crate::catalog::CatalogSources,
    mut commands: Commands,
) {
    for (entity, parent, member) in &members {
        if parent.parent() != event.page
            || sources.id(member.target).as_deref() != Some(event.payload.id.as_str())
        {
            continue;
        }
        if event.payload.selected {
            commands.entity(entity).insert(Selected);
        } else {
            commands.entity(entity).remove::<Selected>();
        }
    }
    commands.trigger(Project { entity: event.page });
}

fn clear(
    event: On<vmux_ecs::UiEvent<ManagerSelectionCleared>>,
    members: Query<(Entity, &ChildOf), (With<Membership>, With<Selected>)>,
    mut commands: Commands,
) {
    for (entity, parent) in &members {
        if parent.parent() == event.page {
            commands.entity(entity).remove::<Selected>();
        }
    }
    commands.trigger(Project { entity: event.page });
}

fn date(
    event: On<vmux_ecs::UiEvent<ManagerDateFilterAdded>>,
    views: Query<(), With<SessionManagerView>>,
    mut filters: FilterStore,
) {
    if !views.contains(event.page) {
        return;
    }
    let Some(filter) = crate::manager::UpdatedComparisonOps(event.payload.comparison)
        .parse_date(&event.payload.value)
    else {
        return;
    };
    let previous = filters.matching(event.page, &SessionFilter::Updated(filter.clone()));
    let order = previous
        .first()
        .map(|(_, order)| *order)
        .unwrap_or_else(|| filters.next_order(event.page));
    for (entity, _) in previous {
        filters.commands.entity(entity).despawn();
    }
    filters
        .commands
        .spawn((Filter, ChildOf(event.page), Order(order), filter));
    filters.commands.trigger(Project { entity: event.page });
}

fn within(
    event: On<vmux_ecs::UiEvent<ManagerWithinFilterAdded>>,
    views: Query<(), With<SessionManagerView>>,
    mut filters: FilterStore,
) {
    if !views.contains(event.page) {
        return;
    }
    let Some(filter) = crate::manager::UpdatedComparisonOps::within(event.payload.days) else {
        return;
    };
    let previous = filters.matching(event.page, &SessionFilter::Updated(filter.clone()));
    let order = previous
        .first()
        .map(|(_, order)| *order)
        .unwrap_or_else(|| filters.next_order(event.page));
    for (entity, _) in previous {
        filters.commands.entity(entity).despawn();
    }
    filters
        .commands
        .spawn((Filter, ChildOf(event.page), Order(order), filter));
    filters.commands.trigger(Project { entity: event.page });
}

#[derive(QueryData)]
pub(super) struct FilterRecord {
    pub(super) entity: Entity,
    pub(super) parent: &'static ChildOf,
    pub(super) order: &'static Order,
    pub(super) current: Has<CurrentFilter>,
    pub(super) archived: Has<ArchivedFilter>,
    pub(super) stage: Option<&'static StageFilter>,
    pub(super) agent: Option<&'static AgentFilter>,
    pub(super) project: Option<&'static ProjectFilter>,
    pub(super) updated: Option<&'static UpdatedFilter>,
}

#[derive(SystemParam)]
struct FilterStore<'w, 's> {
    records: Query<'w, 's, FilterRecord, With<Filter>>,
    commands: Commands<'w, 's>,
}

impl FilterStore<'_, '_> {
    fn matching(&self, owner: Entity, requested: &SessionFilter) -> Vec<(Entity, u32)> {
        let mut matched = Vec::new();
        for record in &self.records {
            if record.parent.parent() != owner {
                continue;
            }
            let same = match requested {
                SessionFilter::Current | SessionFilter::Archived | SessionFilter::Stage(_) => {
                    record.current || record.archived || record.stage.is_some()
                }
                SessionFilter::Agent(_) => record.agent.is_some(),
                SessionFilter::Project(_) => record.project.is_some(),
                SessionFilter::Updated(_) => record.updated.is_some(),
            };
            if same {
                matched.push((record.entity, record.order.0));
            }
        }
        matched.sort_by_key(|(entity, order)| (*order, *entity));
        matched
    }

    fn next_order(&self, owner: Entity) -> u32 {
        let mut order = 0;
        for record in &self.records {
            if record.parent.parent() == owner {
                order = order.max(record.order.0.saturating_add(1));
            }
        }
        order
    }
}

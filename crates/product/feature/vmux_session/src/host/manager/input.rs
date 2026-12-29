use std::collections::HashMap;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use vmux_ecs::{FilterQuery, Order, Selected};

use super::super::catalog::SessionManagerView;
use super::projection::Membership;
use super::{
    AgentFilter, Filter, ManagerDisplayMode, ManagerFilterOps, Project, ProjectFilter, StageFilter,
    StatusFilter,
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
            .add_observer(within)
            .add_observer(apply_filter);
    }
}

#[derive(EntityEvent)]
struct ApplyManagerFilter {
    #[event_target]
    page: Entity,
    filter: SessionFilter,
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
    mut queries: Query<&mut FilterQuery, With<SessionManagerView>>,
    mut commands: Commands,
) {
    let Ok(mut query) = queries.get_mut(event.page) else {
        return;
    };
    query.0.clone_from(&event.payload.query);
    commands.trigger(Project { entity: event.page });
}

fn add_filter(event: On<vmux_ecs::UiEvent<ManagerFilterAdded>>, mut commands: Commands) {
    if matches!(event.payload.filter, SessionFilter::Updated(_)) {
        return;
    }
    commands.trigger(ApplyManagerFilter {
        page: event.page,
        filter: event.payload.filter.clone(),
    });
}

fn apply_filter(
    event: On<ApplyManagerFilter>,
    views: Query<(), With<SessionManagerView>>,
    records: Query<FilterRecord, With<Filter>>,
    mut commands: Commands,
) {
    if !views.contains(event.page) {
        return;
    }
    let mut previous = Vec::new();
    let mut next_order = 0u32;
    for record in &records {
        if record.parent.parent() != event.page {
            continue;
        }
        next_order = next_order.max(record.order.0.saturating_add(1));
        let same = match &event.filter {
            SessionFilter::Current | SessionFilter::Archived | SessionFilter::Stage(_) => {
                record.status.is_some() || record.stage.is_some()
            }
            SessionFilter::Agent(_) => record.agent.is_some(),
            SessionFilter::Project(_) => record.project.is_some(),
            SessionFilter::Updated(_) => record.updated.is_some(),
        };
        if same {
            previous.push((record.entity, record.order.0));
        }
    }
    previous.sort_by_key(|(entity, order)| (*order, *entity));
    let order = previous
        .first()
        .map(|(_, order)| *order)
        .unwrap_or(next_order);
    for (entity, _) in previous {
        commands.entity(entity).despawn();
    }
    let mut filter = commands.spawn((Filter, ChildOf(event.page), Order(order)));
    match &event.filter {
        SessionFilter::Current => {
            filter.insert(StatusFilter::Current);
        }
        SessionFilter::Archived => {
            filter.insert(StatusFilter::Archived);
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
        SessionFilter::Updated(updated) => {
            filter.insert(updated.clone());
        }
    }
    commands.trigger(Project { entity: event.page });
}

fn remove_filter(
    event: On<vmux_ecs::UiEvent<ManagerFilterRemoved>>,
    records: Query<FilterRecord, With<Filter>>,
    mut commands: Commands,
) {
    let Some(entity) = Entity::try_from_bits(event.payload.id) else {
        return;
    };
    let Ok(record) = records.get(entity) else {
        return;
    };
    if record.parent.parent() != event.page {
        return;
    }
    commands.entity(entity).despawn();
    commands.trigger(Project { entity: event.page });
}

fn category(
    event: On<vmux_ecs::UiEvent<ManagerCategorySelected>>,
    mut queries: Query<&mut FilterQuery, With<SessionManagerView>>,
    records: Query<FilterRecord, With<Filter>>,
    mut commands: Commands,
) {
    let Ok(mut query) = queries.get_mut(event.page) else {
        return;
    };
    query.0.clear();
    for record in &records {
        if record.parent.parent() == event.page
            && (record.status.is_some() || record.stage.is_some())
        {
            commands.entity(record.entity).despawn();
        }
    }
    if event.payload.archived {
        commands.spawn((
            Filter,
            ChildOf(event.page),
            Order(0),
            StatusFilter::Archived,
        ));
    } else if let Some(stage) = &event.payload.stage {
        commands.spawn((
            Filter,
            ChildOf(event.page),
            Order(0),
            StageFilter(crate::StageId(stage.clone())),
        ));
    }
    commands.trigger(Project { entity: event.page });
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
            commands
                .entity(entity)
                .insert(Selected::<Membership>::new());
        } else {
            commands.entity(entity).remove::<Selected<Membership>>();
        }
    }
    commands.trigger(Project { entity: event.page });
}

fn clear(
    event: On<vmux_ecs::UiEvent<ManagerSelectionCleared>>,
    members: Query<(Entity, &ChildOf), (With<Membership>, With<Selected<Membership>>)>,
    mut commands: Commands,
) {
    for (entity, parent) in &members {
        if parent.parent() == event.page {
            commands.entity(entity).remove::<Selected<Membership>>();
        }
    }
    commands.trigger(Project { entity: event.page });
}

fn date(event: On<vmux_ecs::UiEvent<ManagerDateFilterAdded>>, mut commands: Commands) {
    let Some(filter) = crate::manager::UpdatedComparisonOps(event.payload.comparison)
        .parse_date(&event.payload.value)
    else {
        return;
    };
    commands.trigger(ApplyManagerFilter {
        page: event.page,
        filter: SessionFilter::Updated(filter),
    });
}

fn within(event: On<vmux_ecs::UiEvent<ManagerWithinFilterAdded>>, mut commands: Commands) {
    let Some(filter) = crate::manager::UpdatedComparisonOps::within(event.payload.days) else {
        return;
    };
    commands.trigger(ApplyManagerFilter {
        page: event.page,
        filter: SessionFilter::Updated(filter),
    });
}

#[derive(QueryData)]
pub(super) struct FilterRecord {
    pub(super) entity: Entity,
    pub(super) parent: &'static ChildOf,
    pub(super) order: &'static Order,
    pub(super) status: Option<&'static StatusFilter>,
    pub(super) stage: Option<&'static StageFilter>,
    pub(super) agent: Option<&'static AgentFilter>,
    pub(super) project: Option<&'static ProjectFilter>,
    pub(super) updated: Option<&'static UpdatedFilter>,
}

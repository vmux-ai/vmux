use std::collections::HashMap;

use bevy_app::{App, Plugin};
use bevy_cef::prelude::UiInput;
use bevy_ecs::prelude::*;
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
            if let Some(repository) =
                crate::event::SessionRepositoriesOps(repositories).get(&session.id)
                && !repository.project.is_empty()
            {
                *projects.entry(repository.project).or_default() += 1;
            }
        }
        let mut projects = projects.into_iter().collect::<Vec<_>>();
        projects.sort_by_key(|left| left.0.to_lowercase());
        projects
    }
}

fn query(
    event: On<UiInput<ManagerQueryChanged>>,
    mut queries: Query<&mut ManagerQuery, With<SessionManagerView>>,
    mut commands: Commands,
) {
    let Ok(mut query) = queries.get_mut(event.webview) else {
        return;
    };
    query.0.clone_from(&event.payload.query);
    commands.trigger(Project {
        entity: event.webview,
    });
}

fn add_filter(
    event: On<UiInput<ManagerFilterAdded>>,
    views: Query<(), With<SessionManagerView>>,
    records: FilterReads,
    mut commands: Commands,
) {
    if !views.contains(event.webview) || matches!(event.payload.filter, SessionFilter::Updated(_)) {
        return;
    }
    let previous = records.matching(event.webview, &event.payload.filter);
    let order = previous
        .first()
        .map(|(_, order)| *order)
        .unwrap_or_else(|| records.next_order(event.webview));
    for (entity, _) in previous {
        commands.entity(entity).despawn();
    }
    let mut filter = commands.spawn((Filter, ChildOf(event.webview), Order(order)));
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
    commands.trigger(Project {
        entity: event.webview,
    });
}

fn remove_filter(
    event: On<UiInput<ManagerFilterRemoved>>,
    records: FilterReads,
    mut commands: Commands,
) {
    let Some(entity) = Entity::try_from_bits(event.payload.id) else {
        return;
    };
    let Ok((_, parent, ..)) = records.records.get(entity) else {
        return;
    };
    if parent.parent() != event.webview {
        return;
    }
    commands.entity(entity).despawn();
    commands.trigger(Project {
        entity: event.webview,
    });
}

fn category(
    event: On<UiInput<ManagerCategorySelected>>,
    mut queries: Query<&mut ManagerQuery, With<SessionManagerView>>,
    records: FilterReads,
    mut commands: Commands,
) {
    let Ok(mut query) = queries.get_mut(event.webview) else {
        return;
    };
    query.0.clear();
    for (entity, _) in records.matching(event.webview, &SessionFilter::Current) {
        commands.entity(entity).despawn();
    }
    if event.payload.archived {
        commands.spawn((Filter, ChildOf(event.webview), Order(0), ArchivedFilter));
    } else if let Some(stage) = &event.payload.stage {
        commands.spawn((
            Filter,
            ChildOf(event.webview),
            Order(0),
            StageFilter(crate::StageId(stage.clone())),
        ));
    }
    commands.trigger(Project {
        entity: event.webview,
    });
}

fn mode(
    event: On<UiInput<ManagerModeChanged>>,
    mut modes: Query<&mut ManagerDisplayMode, With<SessionManagerView>>,
    mut commands: Commands,
) {
    let Ok(mut mode) = modes.get_mut(event.webview) else {
        return;
    };
    mode.0 = event.payload.grid;
    commands.trigger(Project {
        entity: event.webview,
    });
}

fn select(
    event: On<UiInput<ManagerSelectionChanged>>,
    members: Query<(Entity, &ChildOf, &Membership), With<Membership>>,
    sources: crate::catalog::CatalogSources,
    mut commands: Commands,
) {
    for (entity, parent, member) in &members {
        if parent.parent() != event.webview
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
    commands.trigger(Project {
        entity: event.webview,
    });
}

fn clear(
    event: On<UiInput<ManagerSelectionCleared>>,
    members: Query<(Entity, &ChildOf), (With<Membership>, With<Selected>)>,
    mut commands: Commands,
) {
    for (entity, parent) in &members {
        if parent.parent() == event.webview {
            commands.entity(entity).remove::<Selected>();
        }
    }
    commands.trigger(Project {
        entity: event.webview,
    });
}

fn date(
    event: On<UiInput<ManagerDateFilterAdded>>,
    views: Query<(), With<SessionManagerView>>,
    records: FilterReads,
    mut commands: Commands,
) {
    if !views.contains(event.webview) {
        return;
    }
    let Some(filter) = UpdatedFilter::from_date(event.payload.comparison, &event.payload.value)
    else {
        return;
    };
    let previous = records.matching(event.webview, &SessionFilter::Updated(filter.clone()));
    let order = previous
        .first()
        .map(|(_, order)| *order)
        .unwrap_or_else(|| records.next_order(event.webview));
    for (entity, _) in previous {
        commands.entity(entity).despawn();
    }
    commands.spawn((Filter, ChildOf(event.webview), Order(order), filter));
    commands.trigger(Project {
        entity: event.webview,
    });
}

fn within(
    event: On<UiInput<ManagerWithinFilterAdded>>,
    views: Query<(), With<SessionManagerView>>,
    records: FilterReads,
    mut commands: Commands,
) {
    if !views.contains(event.webview) {
        return;
    }
    let Some(filter) = UpdatedFilter::within(event.payload.days) else {
        return;
    };
    let previous = records.matching(event.webview, &SessionFilter::Updated(filter.clone()));
    let order = previous
        .first()
        .map(|(_, order)| *order)
        .unwrap_or_else(|| records.next_order(event.webview));
    for (entity, _) in previous {
        commands.entity(entity).despawn();
    }
    commands.spawn((Filter, ChildOf(event.webview), Order(order), filter));
    commands.trigger(Project {
        entity: event.webview,
    });
}

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct FilterReads<'w, 's> {
    pub(super) records: Query<
        'w,
        's,
        (
            Entity,
            &'static ChildOf,
            &'static Order,
            Has<CurrentFilter>,
            Has<ArchivedFilter>,
            Option<&'static StageFilter>,
            Option<&'static AgentFilter>,
            Option<&'static ProjectFilter>,
            Option<&'static UpdatedFilter>,
        ),
        With<Filter>,
    >,
}

impl FilterReads<'_, '_> {
    pub(super) fn values(&self, owner: Entity) -> Vec<(Entity, SessionFilter)> {
        let mut values = Vec::new();
        for (entity, parent, order, current, archived, stage, agent, project, updated) in
            &self.records
        {
            if parent.parent() != owner {
                continue;
            }
            let value = if current {
                SessionFilter::Current
            } else if archived {
                SessionFilter::Archived
            } else if let Some(stage) = stage {
                SessionFilter::Stage(stage.0.0.clone())
            } else if let Some(agent) = agent {
                SessionFilter::Agent(agent.0.clone())
            } else if let Some(project) = project {
                SessionFilter::Project(project.0.clone())
            } else if let Some(updated) = updated {
                SessionFilter::Updated(updated.clone())
            } else {
                continue;
            };
            values.push((order.0, entity, value));
        }
        values.sort_by_key(|(order, entity, _)| (*order, *entity));
        values
            .into_iter()
            .map(|(_, entity, value)| (entity, value))
            .collect()
    }

    fn matching(&self, owner: Entity, requested: &SessionFilter) -> Vec<(Entity, u32)> {
        let mut matched = Vec::new();
        for (entity, parent, order, current, archived, stage, agent, project, updated) in
            &self.records
        {
            if parent.parent() != owner {
                continue;
            }
            let same = match requested {
                SessionFilter::Current | SessionFilter::Archived | SessionFilter::Stage(_) => {
                    current || archived || stage.is_some()
                }
                SessionFilter::Agent(_) => agent.is_some(),
                SessionFilter::Project(_) => project.is_some(),
                SessionFilter::Updated(_) => updated.is_some(),
            };
            if same {
                matched.push((entity, order.0));
            }
        }
        matched.sort_by_key(|(entity, order)| (*order, *entity));
        matched
    }

    fn next_order(&self, owner: Entity) -> u32 {
        let mut order = 0;
        for (_, parent, current, ..) in &self.records {
            if parent.parent() == owner {
                order = order.max(current.0.saturating_add(1));
            }
        }
        order
    }
}

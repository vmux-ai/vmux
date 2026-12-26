use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::{
    CascadeRemovePlugin, DespawnChildrenOnRemovePlugin, EntityTarget, PageMetadata,
    UiIpcEventPlugin, UiState, UiStatePlugin,
};

use commands::CommandsPlugin;
use input::InputPlugin;
use projection::{Membership, ProjectionPlugin};

use crate::event::{
    ManagerCategorySelected, ManagerDateFilterAdded, ManagerFilterAdded, ManagerFilterRemoved,
    ManagerModeChanged, ManagerQueryChanged, ManagerSelectionChanged, ManagerSelectionCleared,
    ManagerWithinFilterAdded,
};
use crate::manager::{SessionFilter, StageGroup};
use crate::state::ManagerUiState;
use crate::{Route, SessionSummary, SessionSummaryProjection, StageSummary};

use super::catalog::SessionManagerView;

mod commands;
mod filters;
mod input;
mod projection;
#[cfg(test)]
mod tests;

pub(super) struct ManagerPlugin;

impl Plugin for ManagerPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(
            (
                super::manager_operations::ManagerOperationsPlugin,
                CommandsPlugin,
                InputPlugin,
                ProjectionPlugin,
                DespawnChildrenOnRemovePlugin::<
                    SessionManagerView,
                    Or<(With<Membership>, With<Filter>)>,
                >::default(),
                CascadeRemovePlugin::<
                    SessionManagerView,
                    (
                        ManagerQuery,
                        ManagerFilters,
                        ManagerDisplayMode,
                        UiState<ManagerUiState>,
                    ),
                >::default(),
            ),
        )
        .add_plugins(UiStatePlugin::<ManagerUiState>::default())
        .add_plugins(UiIpcEventPlugin::<(
            ManagerQueryChanged,
            ManagerFilterAdded,
            ManagerFilterRemoved,
            ManagerCategorySelected,
            ManagerModeChanged,
            ManagerSelectionChanged,
            ManagerSelectionCleared,
            ManagerDateFilterAdded,
            ManagerWithinFilterAdded,
        )>::default())
        .add_observer(attach);
    }
}

#[derive(Component, Default)]
pub(super) struct ManagerQuery(pub(super) String);

#[derive(Component, Default)]
pub(super) struct ManagerFilters;

#[derive(Component)]
pub(super) struct Filter;

#[derive(Component)]
pub(super) struct CurrentFilter;

#[derive(Component)]
pub(super) struct ArchivedFilter;

#[derive(Component)]
pub(super) struct StageFilter(pub(super) crate::StageId);

#[derive(Component)]
pub(super) struct AgentFilter(pub(super) String);

#[derive(Component)]
pub(super) struct ProjectFilter(pub(super) String);

#[derive(Component, Default)]
pub(super) struct ManagerDisplayMode(pub(super) bool);

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct Selected;

#[derive(EntityEvent)]
pub(super) struct Project {
    pub(super) entity: Entity,
}

#[derive(EntityEvent)]
pub(super) struct Publish {
    pub(super) entity: Entity,
}

fn attach(
    event: On<Add<SessionManagerView>>,
    pages: Query<&PageMetadata>,
    profiles: Query<vmux_ecs::profile::ActiveProfileQuery>,
    mut commands: Commands,
) {
    let entity = event.event_target();
    let filters = pages
        .get(entity)
        .map(|page| ManagerFilterOps::route(&page.url))
        .unwrap_or_default();
    let current = profiles.single().ok();
    let mut view = commands.entity(entity);
    view.insert((
        ManagerQuery::default(),
        ManagerFilters,
        ManagerDisplayMode::default(),
        crate::provider::NativeContext::capture(
            current.as_ref().map(|profile| profile.entity),
            current.as_ref().map(|profile| &profile.profile.0),
            current.as_ref().map(|profile| &profile.directories.0),
        ),
        UiState::<ManagerUiState>::default(),
    ));
    if let Some(current) = current {
        view.insert((
            EntityTarget::<vmux_ecs::profile::ActiveProfile>::new(current.entity),
            vmux_ecs::ProfileId(current.profile.0.id().to_string()),
        ));
    }
    for filter in filters {
        commands.trigger(vmux_ecs::UiEvent {
            page: entity,
            payload: ManagerFilterAdded { filter },
        });
    }
    commands.trigger(Project { entity });
}

#[derive(Clone, Copy)]
pub(crate) struct ManagerFilterOps<'a>(pub(crate) &'a [SessionFilter]);

impl ManagerFilterOps<'_> {
    pub(crate) fn from_catalog(
        stages: &[StageSummary],
        sessions: &[SessionSummary],
        search: &str,
    ) -> Vec<StageGroup> {
        let now = vmux_ecs::UnixMillis::now().0;
        let mut groups = stages
            .iter()
            .cloned()
            .map(|stage| StageGroup {
                stage,
                sessions: Vec::new(),
            })
            .collect::<Vec<_>>();
        for session in sessions {
            if !SessionSummaryProjection::matches(session, search) {
                continue;
            }
            if SessionSummaryProjection::is_stale(session, stages, now) {
                let stale_index = match groups.iter().position(|group| group.stage.id == "stale") {
                    Some(index) => index,
                    None => {
                        let index = groups
                            .iter()
                            .position(|group| !group.stage.terminal)
                            .map(|index| index + 1)
                            .unwrap_or(groups.len());
                        groups.insert(
                            index,
                            StageGroup {
                                stage: StageSummary {
                                    id: "stale".into(),
                                    name: "sessions-stale".into(),
                                    order: 0,
                                    terminal: false,
                                },
                                sessions: Vec::new(),
                            },
                        );
                        index
                    }
                };
                groups[stale_index].sessions.push(session.clone());
                continue;
            }
            if let Some(group) = groups
                .iter_mut()
                .find(|group| group.stage.id == session.stage)
            {
                group.sessions.push(session.clone());
                continue;
            }
            groups.push(StageGroup {
                stage: StageSummary {
                    id: session.stage.clone(),
                    name: session.stage.clone(),
                    order: u32::MAX,
                    terminal: false,
                },
                sessions: vec![session.clone()],
            });
        }
        groups
    }

    pub(super) fn archived(sessions: &[SessionSummary], search: &str) -> Vec<StageGroup> {
        vec![StageGroup {
            stage: StageSummary {
                id: "archived".into(),
                name: "common-archived".into(),
                order: u32::MAX,
                terminal: true,
            },
            sessions: sessions
                .iter()
                .filter(|session| SessionSummaryProjection::matches(session, search))
                .cloned()
                .collect(),
        }]
    }

    fn route(route: &str) -> Vec<SessionFilter> {
        let mut filters = Vec::new();
        if let Some(project) = Route::manager_filter(route, "project") {
            filters.push(SessionFilter::Project(project));
        }
        let filter = match Route::manager_filter(route, "status").as_deref() {
            Some("current") => SessionFilter::Current,
            Some("stale") => SessionFilter::Stage("stale".into()),
            Some("archived") => SessionFilter::Archived,
            _ => return filters,
        };
        filters.push(filter);
        filters
    }
}

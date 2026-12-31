use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_api::session::{SessionManagerFilter, SessionManagerRoute};
use vmux_ecs::{
    CascadeRemovePlugin, EntityTarget, FilterQuery, PageMetadata, UiIpcEventPlugin, UiState,
    UiStatePlugin,
};

use commands::CommandsPlugin;
#[cfg(test)]
use filters::FilteredGroups;
pub(crate) use filters::InboxGroups;
use filters::ManagerProjection;
use input::InputPlugin;
use projection::{Membership, ProjectionPlugin};

use crate::event::{
    ManagerCategorySelected, ManagerDateFilterAdded, ManagerFilterAdded, ManagerFilterRemoved,
    ManagerModeChanged, ManagerQueryChanged, ManagerSelectionChanged, ManagerSelectionCleared,
    ManagerWithinFilterAdded,
};
use crate::manager::{SessionFilter, StageGroup};
use crate::state::ManagerUiState;
use crate::{SessionSummary, SessionSummaryProjection, StageSummary};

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
        app.add_plugins((
            super::manager_operations::ManagerOperationsPlugin,
            CommandsPlugin,
            InputPlugin,
            ProjectionPlugin,
            CascadeRemovePlugin::<
                SessionManagerView,
                (
                    FilterQuery,
                    ManagerFilters,
                    ManagerDisplayMode,
                    UiState<ManagerUiState>,
                ),
            >::default(),
        ))
        .add_observer(despawn_children)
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

fn despawn_children(
    removed: On<Remove<SessionManagerView>>,
    children: Query<(Entity, &ChildOf), Or<(With<Membership>, With<Filter>)>>,
    mut commands: Commands,
) {
    let parent_entity = removed.event_target();
    for (child, parent) in &children {
        if parent.parent() == parent_entity {
            commands.entity(child).try_despawn();
        }
    }
}

#[derive(Component, Default)]
pub(super) struct ManagerFilters;

#[derive(Component)]
pub(super) struct Filter;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StatusFilter {
    Current,
    Archived,
}

#[derive(Component)]
pub(super) struct StageFilter(pub(super) crate::StageId);

#[derive(Component)]
pub(super) struct AgentFilter(pub(super) String);

#[derive(Component)]
pub(super) struct ProjectFilter(pub(super) String);

#[derive(Component, Default)]
pub(super) struct ManagerDisplayMode(pub(super) bool);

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
    profiles: Query<vmux_profile::ActiveProfileQuery>,
    mut commands: Commands,
) {
    let entity = event.event_target();
    let filters = pages
        .get(entity)
        .map(|page| {
            let mut filters = Vec::new();
            if let Some(project) = Option::<String>::from(SessionManagerFilter(
                SessionManagerRoute(&page.url),
                "project",
            )) {
                filters.push(SessionFilter::Project(project));
            }
            let filter = match Option::<String>::from(SessionManagerFilter(
                SessionManagerRoute(&page.url),
                "status",
            ))
            .as_deref()
            {
                Some("current") => Some(SessionFilter::Current),
                Some("stale") => Some(SessionFilter::Stage("stale".into())),
                Some("archived") => Some(SessionFilter::Archived),
                _ => None,
            };
            if let Some(filter) = filter {
                filters.push(filter);
            }
            filters
        })
        .unwrap_or_default();
    let current = profiles.single().ok();
    let mut view = commands.entity(entity);
    view.insert((
        FilterQuery::default(),
        ManagerFilters,
        ManagerDisplayMode::default(),
        crate::provider::NativeContext::from((
            current.as_ref().map(|profile| profile.entity),
            current.as_ref().map(|profile| &profile.profile.0),
            current.as_ref().map(|profile| &profile.directories.0),
        )),
        UiState::<ManagerUiState>::default(),
    ));
    if let Some(current) = current {
        view.insert((
            EntityTarget::<vmux_profile::ActiveProfile>::new(current.entity),
            vmux_contract::ProfileId(current.profile.0.id().to_string()),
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

pub(crate) struct CatalogGroups<'a> {
    pub(crate) stages: &'a [StageSummary],
    pub(crate) sessions: &'a [SessionSummary],
    pub(crate) search: &'a str,
}

impl From<CatalogGroups<'_>> for Vec<StageGroup> {
    fn from(input: CatalogGroups<'_>) -> Self {
        let now = vmux_ecs::UnixMillis::now().0;
        let mut groups = input
            .stages
            .iter()
            .cloned()
            .map(|stage| StageGroup {
                stage,
                sessions: Vec::new(),
            })
            .collect::<Vec<_>>();
        for session in input.sessions {
            let query = input.search;
            let matched = query.is_empty()
                || session.name.to_ascii_lowercase().contains(query)
                || session.description.to_ascii_lowercase().contains(query)
                || session.cwd.to_ascii_lowercase().contains(query)
                || session.agent.to_ascii_lowercase().contains(query)
                || session.agent_name.to_ascii_lowercase().contains(query)
                || session
                    .conversation_title
                    .to_ascii_lowercase()
                    .contains(query)
                || session.last_prompt.to_ascii_lowercase().contains(query)
                || session.last_message.to_ascii_lowercase().contains(query);
            if !matched {
                continue;
            }
            let terminal = input
                .stages
                .iter()
                .find(|stage| stage.id == session.stage)
                .is_some_and(|stage| stage.terminal);
            let age = crate::SessionAge::from((session.last_activated_at, now));
            let active = matches!(
                session.runtime.as_str(),
                "streaming" | "awaiting" | "installing" | "errored"
            );
            if !terminal && !active && age.0 >= SessionSummaryProjection::STALE_AFTER {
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
}

pub(super) struct ArchivedGroups<'a> {
    pub(super) sessions: &'a [SessionSummary],
    pub(super) search: &'a str,
}

impl From<ArchivedGroups<'_>> for Vec<StageGroup> {
    fn from(input: ArchivedGroups<'_>) -> Self {
        vec![StageGroup {
            stage: StageSummary {
                id: "archived".into(),
                name: "common-archived".into(),
                order: u32::MAX,
                terminal: true,
            },
            sessions: input
                .sessions
                .iter()
                .filter(|session| {
                    let query = input.search;
                    query.is_empty()
                        || session.name.to_ascii_lowercase().contains(query)
                        || session.description.to_ascii_lowercase().contains(query)
                        || session.cwd.to_ascii_lowercase().contains(query)
                        || session.agent.to_ascii_lowercase().contains(query)
                        || session.agent_name.to_ascii_lowercase().contains(query)
                        || session
                            .conversation_title
                            .to_ascii_lowercase()
                            .contains(query)
                        || session.last_prompt.to_ascii_lowercase().contains(query)
                        || session.last_message.to_ascii_lowercase().contains(query)
                })
                .cloned()
                .collect(),
        }]
    }
}

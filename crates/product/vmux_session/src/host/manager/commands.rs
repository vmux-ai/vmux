use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_api::command_bar::OpenRequest;
use vmux_api::open_target::OpenTarget;
use vmux_ecs::{FilterQuery, Selected, UiEvent};
use vmux_manifest::command::{CommandBindingPlugin, CommandDispatch};

use crate::event::{
    ManagerCategorySelected, ManagerModeChanged, ManagerQueryChanged, ManagerSelectionCleared,
    SessionsArchive,
};

use super::super::catalog::SessionManagerView;
use super::StatusFilter;
use super::projection::Membership;

pub(super) struct CommandsPlugin;

impl Plugin for CommandsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(CommandBindingPlugin {
            registrations: &[
                SessionsNewBinding::COMMAND_BINDING,
                SessionsViewModeBinding::COMMAND_BINDING,
                SessionsCategoryBinding::COMMAND_BINDING,
                SessionsArchiveSelectedBinding::COMMAND_BINDING,
                SessionsClearSelectionBinding::COMMAND_BINDING,
                SessionsFilterBinding::COMMAND_BINDING,
            ],
        })
        .add_observer(open_new)
        .add_observer(set_view_mode)
        .add_observer(select_category)
        .add_observer(archive_selected)
        .add_observer(clear_selection)
        .add_observer(toggle_filter);
    }
}

#[vmux_manifest::command::command]
struct SessionsNewBinding;

#[vmux_manifest::command::command(binding)]
#[derive(Component)]
struct SessionsViewModeBinding(bool);

impl TryFrom<&str> for SessionsViewModeBinding {
    type Error = ();

    fn try_from(id: &str) -> Result<Self, Self::Error> {
        match id {
            "sessions_view_list" => Ok(Self(false)),
            "sessions_view_board" => Ok(Self(true)),
            _ => Err(()),
        }
    }
}

#[vmux_manifest::command::command(binding)]
#[derive(Component)]
struct SessionsCategoryBinding(bool);

impl TryFrom<&str> for SessionsCategoryBinding {
    type Error = ();

    fn try_from(id: &str) -> Result<Self, Self::Error> {
        match id {
            "sessions_category_inbox" => Ok(Self(false)),
            "sessions_category_archived" => Ok(Self(true)),
            _ => Err(()),
        }
    }
}

#[vmux_manifest::command::command]
struct SessionsArchiveSelectedBinding;

#[vmux_manifest::command::command]
struct SessionsClearSelectionBinding;

#[vmux_manifest::command::command]
struct SessionsFilterBinding;

fn open_new(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<SessionsNewBinding>>,
    views: Query<(), With<SessionManagerView>>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let page = trigger.event().invocation.caller;
    if !views.contains(page) {
        return;
    }
    commands.trigger(UiEvent {
        page,
        payload: OpenRequest {
            value: "vmux://start/".to_string(),
            open: Some(OpenTarget::InPlace),
        },
    });
}

fn set_view_mode(
    trigger: On<CommandDispatch>,
    bindings: Query<&SessionsViewModeBinding>,
    views: Query<(), With<SessionManagerView>>,
    mut commands: Commands,
) {
    let Ok(binding) = bindings.get(trigger.event_target()) else {
        return;
    };
    let page = trigger.event().invocation.caller;
    if !views.contains(page) {
        return;
    }
    commands.trigger(UiEvent {
        page,
        payload: ManagerModeChanged { grid: binding.0 },
    });
}

fn select_category(
    trigger: On<CommandDispatch>,
    bindings: Query<&SessionsCategoryBinding>,
    views: Query<(), With<SessionManagerView>>,
    mut commands: Commands,
) {
    let Ok(binding) = bindings.get(trigger.event_target()) else {
        return;
    };
    let page = trigger.event().invocation.caller;
    if !views.contains(page) {
        return;
    }
    commands.trigger(UiEvent {
        page,
        payload: ManagerCategorySelected {
            stage: None,
            archived: binding.0,
        },
    });
}

fn archive_selected(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<SessionsArchiveSelectedBinding>>,
    views: Query<(), With<SessionManagerView>>,
    members: Query<(&ChildOf, &Membership), With<Selected<Membership>>>,
    status_filters: Query<(&ChildOf, &StatusFilter)>,
    sources: crate::catalog::CatalogSources,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let page = trigger.event().invocation.caller;
    if !views.contains(page) {
        return;
    }
    let mut ids = Vec::new();
    for (parent, member) in &members {
        if parent.parent() != page {
            continue;
        }
        if let Some(id) = sources.id(member.target) {
            ids.push(id);
        }
    }
    if ids.is_empty() {
        return;
    }
    let viewing_archived = status_filters
        .iter()
        .any(|(parent, status)| parent.parent() == page && *status == StatusFilter::Archived);
    commands.trigger(UiEvent {
        page,
        payload: SessionsArchive {
            ids,
            archived: !viewing_archived,
        },
    });
    commands.trigger(UiEvent {
        page,
        payload: ManagerSelectionCleared,
    });
}

fn clear_selection(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<SessionsClearSelectionBinding>>,
    views: Query<&FilterQuery, With<SessionManagerView>>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let page = trigger.event().invocation.caller;
    let Ok(query) = views.get(page) else {
        return;
    };
    commands.trigger(UiEvent {
        page,
        payload: ManagerSelectionCleared,
    });
    if !query.0.is_empty() {
        commands.trigger(UiEvent {
            page,
            payload: ManagerQueryChanged {
                query: String::new(),
            },
        });
    }
}

fn toggle_filter(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<SessionsFilterBinding>>,
    views: Query<&FilterQuery, With<SessionManagerView>>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let page = trigger.event().invocation.caller;
    let Ok(query) = views.get(page) else {
        return;
    };
    let next = if query.0.starts_with('#') {
        String::new()
    } else {
        "#".to_string()
    };
    commands.trigger(UiEvent {
        page,
        payload: ManagerQueryChanged { query: next },
    });
}

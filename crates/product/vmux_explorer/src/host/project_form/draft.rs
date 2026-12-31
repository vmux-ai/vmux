use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{PageMetadata, UiEvent, UiStateWrite};
use vmux_project::ProjectRoute;
use vmux_project::contract::{
    ProjectActionMenuRequest, ProjectDeleteConfirmRequest, ProjectFormCloseRequest,
    ProjectFormNameRequest, ProjectFormOpenRequest, ProjectFormRepositoryRequest,
    ProjectFormSourceRequest, ProjectFormUiState, ProjectSessionsViewRequest, ProjectSourceKind,
};

use super::ProjectFormSession;

pub(super) struct DraftPlugin;

impl Plugin for DraftPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(open_form)
            .add_observer(close_form)
            .add_observer(set_name)
            .add_observer(set_source)
            .add_observer(set_repository)
            .add_observer(set_action_menu)
            .add_observer(set_delete_confirm)
            .add_observer(set_sessions_view)
            .add_systems(Update, reset_on_navigate);
    }
}

fn open_form(
    trigger: On<UiEvent<ProjectFormOpenRequest>>,
    pages: Query<&PageMetadata>,
    mut sessions: Query<&mut ProjectFormSession>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let webview = event.page;
    let Ok(page) = pages.get(webview) else {
        return;
    };
    if <&str>::try_from(ProjectRoute(&page.url)).is_err() {
        return;
    }
    let url = page.url.clone();
    let mut state = sessions
        .get(webview)
        .map_or_else(|_| ProjectFormUiState::default(), |s| s.state.clone());
    state.request_id = uuid::Uuid::new_v4().to_string();
    state.folder = None;
    state.pending = false;
    state.error = None;
    state.saved = None;
    state.open = true;
    state.menu_open = None;
    state.confirm_delete = None;
    match event.payload.project.clone() {
        Some(entry) => {
            state.editing = Some(entry.id);
            state.revision = entry.revision;
            state.name = entry.name;
            state.directory = entry.path;
            state.source = if entry.repository.is_some() {
                ProjectSourceKind::Github
            } else {
                ProjectSourceKind::Local
            };
            state.repository = entry.repository.unwrap_or_default();
            state.name_edited = true;
        }
        None => {
            state.editing = None;
            state.revision = 0;
            state.name.clear();
            state.directory.clear();
            state.repository.clear();
            state.source = ProjectSourceKind::New;
            state.name_edited = false;
        }
    }
    if let Ok(mut session) = sessions.get_mut(webview) {
        session.url = url;
        session.state = state.clone();
    } else {
        commands.entity(webview).insert(ProjectFormSession {
            url,
            state: state.clone(),
        });
    }
    commands.trigger(UiStateWrite::<ProjectFormUiState>::from_event(
        webview, &state,
    ));
}

fn close_form(
    trigger: On<UiEvent<ProjectFormCloseRequest>>,
    pages: Query<&PageMetadata>,
    mut sessions: Query<&mut ProjectFormSession>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok(page) = pages.get(webview) else {
        return;
    };
    let url = page.url.clone();
    let state = if let Ok(mut session) = sessions.get_mut(webview) {
        session.url = url;
        session.state.open = false;
        session.state.error = None;
        session.state.clone()
    } else {
        let state = ProjectFormUiState {
            open: false,
            error: None,
            ..Default::default()
        };
        commands.entity(webview).insert(ProjectFormSession {
            url,
            state: state.clone(),
        });
        state
    };
    commands.trigger(UiStateWrite::<ProjectFormUiState>::from_event(
        webview, &state,
    ));
}

fn set_name(
    trigger: On<UiEvent<ProjectFormNameRequest>>,
    pages: Query<&PageMetadata>,
    mut sessions: Query<&mut ProjectFormSession>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let webview = event.page;
    let Ok(page) = pages.get(webview) else {
        return;
    };
    let url = page.url.clone();
    let name = event.payload.name.clone();
    let state = if let Ok(mut session) = sessions.get_mut(webview) {
        session.url = url;
        session.state.name = name;
        session.state.name_edited = true;
        session.state.clone()
    } else {
        let state = ProjectFormUiState {
            name,
            name_edited: true,
            ..Default::default()
        };
        commands.entity(webview).insert(ProjectFormSession {
            url,
            state: state.clone(),
        });
        state
    };
    commands.trigger(UiStateWrite::<ProjectFormUiState>::from_event(
        webview, &state,
    ));
}

fn set_source(
    trigger: On<UiEvent<ProjectFormSourceRequest>>,
    pages: Query<&PageMetadata>,
    mut sessions: Query<&mut ProjectFormSession>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let webview = event.page;
    let Ok(page) = pages.get(webview) else {
        return;
    };
    let url = page.url.clone();
    let source = event.payload.source;
    let state = if let Ok(mut session) = sessions.get_mut(webview) {
        session.url = url;
        session.state.source = source;
        session.state.clone()
    } else {
        let state = ProjectFormUiState {
            source,
            ..Default::default()
        };
        commands.entity(webview).insert(ProjectFormSession {
            url,
            state: state.clone(),
        });
        state
    };
    commands.trigger(UiStateWrite::<ProjectFormUiState>::from_event(
        webview, &state,
    ));
}

fn set_repository(
    trigger: On<UiEvent<ProjectFormRepositoryRequest>>,
    pages: Query<&PageMetadata>,
    mut sessions: Query<&mut ProjectFormSession>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let webview = event.page;
    let Ok(page) = pages.get(webview) else {
        return;
    };
    let url = page.url.clone();
    let repository = event.payload.repository.clone();
    let mut state = sessions
        .get(webview)
        .map_or_else(|_| ProjectFormUiState::default(), |s| s.state.clone());
    if !state.name_edited
        && let Some(label) = repository.trim().trim_end_matches('/').rsplit('/').next()
    {
        state.name = label.trim_end_matches(".git").to_string();
    }
    state.repository = repository;
    if let Ok(mut session) = sessions.get_mut(webview) {
        session.url = url;
        session.state = state.clone();
    } else {
        commands.entity(webview).insert(ProjectFormSession {
            url,
            state: state.clone(),
        });
    }
    commands.trigger(UiStateWrite::<ProjectFormUiState>::from_event(
        webview, &state,
    ));
}

fn set_action_menu(
    trigger: On<UiEvent<ProjectActionMenuRequest>>,
    pages: Query<&PageMetadata>,
    mut sessions: Query<&mut ProjectFormSession>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let webview = event.page;
    let Ok(page) = pages.get(webview) else {
        return;
    };
    let url = page.url.clone();
    let menu_open = event.payload.url.clone();
    let state = if let Ok(mut session) = sessions.get_mut(webview) {
        session.url = url;
        session.state.menu_open = menu_open;
        session.state.clone()
    } else {
        let state = ProjectFormUiState {
            menu_open,
            ..Default::default()
        };
        commands.entity(webview).insert(ProjectFormSession {
            url,
            state: state.clone(),
        });
        state
    };
    commands.trigger(UiStateWrite::<ProjectFormUiState>::from_event(
        webview, &state,
    ));
}

fn set_delete_confirm(
    trigger: On<UiEvent<ProjectDeleteConfirmRequest>>,
    pages: Query<&PageMetadata>,
    mut sessions: Query<&mut ProjectFormSession>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let webview = event.page;
    let Ok(page) = pages.get(webview) else {
        return;
    };
    let url = page.url.clone();
    let confirm_delete = event.payload.url.clone();
    let state = if let Ok(mut session) = sessions.get_mut(webview) {
        session.url = url;
        session.state.menu_open = None;
        session.state.confirm_delete = confirm_delete;
        session.state.clone()
    } else {
        let state = ProjectFormUiState {
            menu_open: None,
            confirm_delete,
            ..Default::default()
        };
        commands.entity(webview).insert(ProjectFormSession {
            url,
            state: state.clone(),
        });
        state
    };
    commands.trigger(UiStateWrite::<ProjectFormUiState>::from_event(
        webview, &state,
    ));
}

fn set_sessions_view(
    trigger: On<UiEvent<ProjectSessionsViewRequest>>,
    pages: Query<&PageMetadata>,
    mut sessions: Query<&mut ProjectFormSession>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let webview = event.page;
    let Ok(page) = pages.get(webview) else {
        return;
    };
    let url = page.url.clone();
    let view = event.payload.view;
    let state = if let Ok(mut session) = sessions.get_mut(webview) {
        session.url = url;
        session.state.sessions_view = view;
        session.state.clone()
    } else {
        let state = ProjectFormUiState {
            sessions_view: view,
            ..Default::default()
        };
        commands.entity(webview).insert(ProjectFormSession {
            url,
            state: state.clone(),
        });
        state
    };
    commands.trigger(UiStateWrite::<ProjectFormUiState>::from_event(
        webview, &state,
    ));
}

fn reset_on_navigate(
    mut pages: Populated<(Entity, &PageMetadata, &mut ProjectFormSession), Changed<PageMetadata>>,
    mut commands: Commands,
) {
    for (entity, page, mut session) in &mut pages {
        if session.url == page.url {
            continue;
        }
        session.url.clone_from(&page.url);
        session.state.open = false;
        session.state.menu_open = None;
        session.state.confirm_delete = None;
        session.state.error = None;
        session.state.saved = None;
        let state = session.state.clone();
        commands.trigger(UiStateWrite::<ProjectFormUiState>::from_event(
            entity, &state,
        ));
    }
}

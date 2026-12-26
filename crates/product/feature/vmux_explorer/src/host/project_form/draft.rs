use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{UiEvent, UiStateWrite};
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

#[derive(SystemParam)]
struct DraftSession<'w, 's> {
    pages: Query<'w, 's, &'static vmux_ecs::PageMetadata>,
    sessions: Query<'w, 's, &'static mut ProjectFormSession>,
    commands: Commands<'w, 's>,
}

impl DraftSession<'_, '_> {
    fn mutate(
        &mut self,
        webview: Entity,
        require_project_page: bool,
        update: impl FnOnce(&mut ProjectFormUiState),
    ) {
        let Ok(page) = self.pages.get(webview) else {
            return;
        };
        if require_project_page && !ProjectRoute(&page.url).is_page() {
            return;
        }
        let url = page.url.clone();
        if let Ok(mut session) = self.sessions.get_mut(webview) {
            session.url = url;
            update(&mut session.state);
            let state = session.state.clone();
            self.commands
                .trigger(UiStateWrite::<ProjectFormUiState>::from_event(
                    webview, &state,
                ));
            return;
        }
        let mut state = ProjectFormUiState::default();
        update(&mut state);
        let published = state.clone();
        self.commands
            .entity(webview)
            .insert(ProjectFormSession { url, state });
        self.commands
            .trigger(UiStateWrite::<ProjectFormUiState>::from_event(
                webview, &published,
            ));
    }
}

fn open_form(trigger: On<UiEvent<ProjectFormOpenRequest>>, mut draft: DraftSession) {
    let event = trigger.event();
    let entry = event.payload.project.clone();
    draft.mutate(event.page, true, |state| {
        state.request_id = uuid::Uuid::new_v4().to_string();
        state.folder = None;
        state.pending = false;
        state.error = None;
        state.saved = None;
        state.open = true;
        state.menu_open = None;
        state.confirm_delete = None;
        match entry {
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
    });
}

fn close_form(trigger: On<UiEvent<ProjectFormCloseRequest>>, mut draft: DraftSession) {
    draft.mutate(trigger.event().page, false, |state| {
        state.open = false;
        state.error = None;
    });
}

fn set_name(trigger: On<UiEvent<ProjectFormNameRequest>>, mut draft: DraftSession) {
    let event = trigger.event();
    let name = event.payload.name.clone();
    draft.mutate(event.page, false, |state| {
        state.name = name;
        state.name_edited = true;
    });
}

fn set_source(trigger: On<UiEvent<ProjectFormSourceRequest>>, mut draft: DraftSession) {
    let event = trigger.event();
    let source = event.payload.source;
    draft.mutate(event.page, false, |state| {
        state.source = source;
    });
}

fn set_repository(trigger: On<UiEvent<ProjectFormRepositoryRequest>>, mut draft: DraftSession) {
    let event = trigger.event();
    let repository = event.payload.repository.clone();
    draft.mutate(event.page, false, |state| {
        if !state.name_edited
            && let Some(label) = repository.trim().trim_end_matches('/').rsplit('/').next()
        {
            state.name = label.trim_end_matches(".git").to_string();
        }
        state.repository = repository;
    });
}

fn set_action_menu(trigger: On<UiEvent<ProjectActionMenuRequest>>, mut draft: DraftSession) {
    let event = trigger.event();
    let url = event.payload.url.clone();
    draft.mutate(event.page, false, |state| {
        state.menu_open = url;
    });
}

fn set_delete_confirm(trigger: On<UiEvent<ProjectDeleteConfirmRequest>>, mut draft: DraftSession) {
    let event = trigger.event();
    let url = event.payload.url.clone();
    draft.mutate(event.page, false, |state| {
        state.menu_open = None;
        state.confirm_delete = url;
    });
}

fn set_sessions_view(trigger: On<UiEvent<ProjectSessionsViewRequest>>, mut draft: DraftSession) {
    let event = trigger.event();
    let view = event.payload.view;
    draft.mutate(event.page, false, |state| {
        state.sessions_view = view;
    });
}

fn reset_on_navigate(
    mut pages: Populated<
        (Entity, &vmux_ecs::PageMetadata, &mut ProjectFormSession),
        Changed<vmux_ecs::PageMetadata>,
    >,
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

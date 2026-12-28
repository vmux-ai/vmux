use std::path::Path;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_cef::prelude::Browsers;
use vmux_contract::layout::projection::{SpaceFormProjection, SpacesProjection};
use vmux_contract::layout::space::{FocusedSpace, Space, SpaceHierarchy, SpaceId};
use vmux_contract::layout::surface::LayoutCef;
use vmux_contract::layout::tab::Tab;
use vmux_contract::layout::window::WindowScope;
use vmux_ecs::page::PageReady;
use vmux_ecs::ui::UiIpcReady;
use vmux_ecs::{UiState, UiStateWrite};
use vmux_feature::settings::SettingsSaveRequest;
use vmux_profile::ActiveProfileQuery;

use crate::settings::{SpaceConfig, SpaceConfigRead, SpaceKey};

use super::super::spaces::{SpaceSelection, Spaces, SpacesPageSnapshot};
use super::{SpaceListRow, SpaceWindow};
use crate::event::{
    ProjectActivateRequest, ProjectForgetRequest, SpaceFormCloseRequest, SpaceFormInputRequest,
    SpaceFormOpenRequest, SpaceFormRegenerateRequest, SpaceFormState, SpaceRow, SpacesListEvent,
    SpacesUiState,
};

pub(super) struct SpaceSurfacePlugin;

impl Plugin for SpaceSurfacePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(open_form)
            .add_observer(edit_form)
            .add_observer(regenerate_form)
            .add_observer(close_form)
            .add_observer(project_activate)
            .add_observer(project_forget)
            .add_observer(reset_sent)
            .add_systems(Update, open_requested_form)
            .add_systems(Update, broadcast_spaces_to_views);
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct SpacesListSent;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(crate) struct SpaceForm(pub(super) SpaceFormState);

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct OpenSpaceForm;

fn reset_sent(
    trigger: On<vmux_ecs::UiPageReady>,
    spaces_views: Query<(), With<Spaces>>,
    cef_views: Query<(), With<LayoutCef>>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    if spaces_views.get(entity).is_err() && cef_views.get(entity).is_err() {
        return;
    }
    commands.entity(entity).remove::<SpacesListSent>();
}

const PLANETS: &[&str] = &[
    "mercury", "venus", "earth", "mars", "jupiter", "saturn", "uranus", "neptune", "ceres",
    "pluto", "haumea", "makemake", "eris",
];

fn open_form(
    trigger: On<vmux_ecs::UiEvent<SpaceFormOpenRequest>>,
    names: Query<&Name, With<Space>>,
    mut commands: Commands,
) {
    let suggestion = if trigger.event().payload.space_id.is_none() {
        let start = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.subsec_nanos() as usize)
            .unwrap_or_default()
            % PLANETS.len();
        (0..PLANETS.len())
            .map(|offset| PLANETS[(start + offset) % PLANETS.len()].to_string())
            .chain((2usize..).map(|suffix| format!("{}-{suffix}", PLANETS[start])))
            .find(|candidate| !names.iter().any(|existing| existing.as_str() == candidate))
            .unwrap_or_default()
    } else {
        String::new()
    };
    let draft = if trigger.event().payload.draft.trim().is_empty() {
        suggestion.clone()
    } else {
        trigger.event().payload.draft.clone()
    };
    let form = SpaceFormState {
        open: true,
        space_id: trigger.event().payload.space_id.clone(),
        draft,
        suggestion,
    };
    commands
        .entity(trigger.event().page)
        .insert((SpaceForm(form.clone()), SpaceFormProjection(form.clone())));
    commands.trigger(UiStateWrite::<SpacesUiState>::from_event(
        trigger.event().page,
        &form,
    ));
}

fn edit_form(
    trigger: On<vmux_ecs::UiEvent<SpaceFormInputRequest>>,
    mut forms: Query<&mut SpaceForm>,
    mut commands: Commands,
) {
    let Ok(mut form) = forms.get_mut(trigger.event().page) else {
        return;
    };
    form.0.draft.clone_from(&trigger.event().payload.draft);
    commands
        .entity(trigger.event().page)
        .insert(SpaceFormProjection(form.0.clone()));
    commands.trigger(UiStateWrite::<SpacesUiState>::from_event(
        trigger.event().page,
        &form.0,
    ));
}

fn regenerate_form(
    trigger: On<vmux_ecs::UiEvent<SpaceFormRegenerateRequest>>,
    names: Query<&Name, With<Space>>,
    mut forms: Query<&mut SpaceForm>,
    mut commands: Commands,
) {
    let Ok(mut form) = forms.get_mut(trigger.event().page) else {
        return;
    };
    let start = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.subsec_nanos() as usize)
        .unwrap_or_default()
        % PLANETS.len();
    let suggestion = (0..PLANETS.len())
        .map(|offset| PLANETS[(start + offset) % PLANETS.len()].to_string())
        .chain((2usize..).map(|suffix| format!("{}-{suffix}", PLANETS[start])))
        .find(|candidate| {
            candidate != &form.0.draft
                && candidate != &form.0.suggestion
                && !names.iter().any(|existing| existing.as_str() == candidate)
        })
        .unwrap_or_default();
    form.0.draft.clone_from(&suggestion);
    form.0.suggestion = suggestion;
    commands
        .entity(trigger.event().page)
        .insert(SpaceFormProjection(form.0.clone()));
    commands.trigger(UiStateWrite::<SpacesUiState>::from_event(
        trigger.event().page,
        &form.0,
    ));
}

fn close_form(trigger: On<vmux_ecs::UiEvent<SpaceFormCloseRequest>>, mut commands: Commands) {
    commands
        .entity(trigger.event().page)
        .remove::<SpaceForm>()
        .insert(SpaceFormProjection(SpaceFormState::default()));
    commands.trigger(UiStateWrite::<SpacesUiState>::from_event(
        trigger.event().page,
        &SpaceFormState::default(),
    ));
}

#[derive(SystemParam)]
pub(super) struct SpaceRows<'w, 's> {
    spaces: Query<'w, 's, SpaceListRow, With<Space>>,
    tabs: Query<'w, 's, (), With<Tab>>,
    settings: SpaceConfigRead<'w, 's>,
    profiles: Query<'w, 's, ActiveProfileQuery>,
}

impl SpaceRows<'_, '_> {
    pub(super) fn list(&self, main: Option<Entity>) -> Vec<SpaceRow> {
        let mut rows: Vec<(u32, SpaceRow)> = Vec::new();
        for row in &self.spaces {
            let (sid, name, is_active, order, children, parent, offline_mode) = (
                row.id,
                row.name,
                row.active,
                row.order,
                row.children,
                row.parent,
                row.offline_mode,
            );
            let local = main.is_none_or(|main| parent.parent() == main);
            let local_tab_count = children
                .map(|children| {
                    children
                        .iter()
                        .filter(|entity| self.tabs.contains(*entity))
                        .count()
                })
                .unwrap_or_default() as u32;
            let offline_only = offline_mode.is_some_and(|mode| mode.0)
                || self
                    .settings
                    .space(&sid.0)
                    .is_some_and(|overrides| overrides.offline_only);
            if let Some((existing_order, row)) =
                rows.iter_mut().find(|(_, existing)| existing.id == sid.0)
            {
                *existing_order =
                    (*existing_order).min(order.map(|order| order.0).unwrap_or(u32::MAX));
                row.offline_only |= offline_only;
                if local {
                    row.is_active = is_active;
                    row.tab_count = local_tab_count;
                }
                continue;
            }
            let startup_dir = self
                .settings
                .startup_dir(&sid.0)
                .map(|path| Self::display_dir(&path))
                .unwrap_or_default();
            rows.push((
                order.map(|order| order.0).unwrap_or(u32::MAX),
                SpaceRow {
                    id: sid.0.clone(),
                    name: name.to_string(),
                    profile: self
                        .profiles
                        .single()
                        .ok()
                        .map_or("Personal", |current| current.name.as_str())
                        .to_string(),
                    is_active: local && is_active,
                    tab_count: if local { local_tab_count } else { 0 },
                    startup_dir,
                    offline_only,
                },
            ));
        }
        rows.sort_by_key(|(order, _)| *order);
        rows.into_iter().map(|(_, row)| row).collect()
    }

    fn display_dir(path: &Path) -> String {
        if let Some(home) = std::env::home_dir()
            && let Ok(relative) = path.strip_prefix(&home)
        {
            return format!("~/{}", relative.to_string_lossy());
        }
        path.to_string_lossy().to_string()
    }
}

fn broadcast_spaces_to_views(
    rows: SpaceRows,
    mut views: Query<
        (
            Entity,
            Option<&mut SpaceSelection>,
            Option<&SpacesPageSnapshot>,
            Has<SpacesListSent>,
            Has<UiIpcReady>,
        ),
        (With<PageReady>, Or<(With<Spaces>, With<LayoutCef>)>),
    >,
    browsers: Option<NonSend<Browsers>>,
    space_window: SpaceWindow,
    layout_ui: Query<(), With<LayoutCef>>,
    spaces_ui: Query<(), With<UiState<SpacesUiState>>>,
    mut commands: Commands,
) {
    for (entity, selection, snapshot, sent, surface_ready) in &mut views {
        let main = space_window
            .window_of(entity)
            .and_then(|window| space_window.main(window));
        let projected = rows.list(main);
        let active = projected
            .iter()
            .position(|space| space.is_active)
            .unwrap_or_default();
        let selected = if let Some(mut selection) = selection {
            if !sent {
                selection.0 = active;
            } else {
                selection.0 = selection.0.min(projected.len().saturating_sub(1));
            }
            selection.0
        } else {
            active
        };
        let payload = SpacesListEvent {
            spaces: projected,
            selected: selected as u32,
        };
        if sent && snapshot.is_some_and(|snapshot| snapshot.0 == payload) {
            continue;
        }
        let can_emit = surface_ready
            || browsers
                .as_ref()
                .is_some_and(|browsers| browsers.can_emit_to(&entity));
        if !can_emit {
            continue;
        }
        if layout_ui.contains(entity) {
            commands
                .entity(entity)
                .insert(SpacesProjection(payload.clone()));
        }
        if spaces_ui.contains(entity) {
            commands.trigger(UiStateWrite::<SpacesUiState>::from_event(entity, &payload));
        }
        commands
            .entity(entity)
            .insert((SpacesListSent, SpacesPageSnapshot(payload)));
    }
}

fn project_activate(
    trigger: On<vmux_ecs::UiEvent<ProjectActivateRequest>>,
    active: FocusedSpace,
    space_hierarchy: SpaceHierarchy,
    scope: WindowScope,
    spaces: Query<&SpaceId, With<Space>>,
    mut config: Query<&mut SpaceConfig>,
    mut saves: MessageWriter<SettingsSaveRequest>,
) {
    let webview = trigger.event().page;
    let pane_id = trigger.event().payload.pane_id;
    let space = if webview == Entity::PLACEHOLDER {
        match pane_id {
            Some(pane_id) => space_hierarchy.resolve_pane(&pane_id.to_string()),
            None => active.entity(),
        }
    } else {
        let origin = scope.current_space(webview);
        match pane_id {
            Some(pane_id) => space_hierarchy
                .resolve_pane(&pane_id.to_string())
                .filter(|space| Some(*space) == origin),
            None => origin,
        }
    };
    let Some(space_id) = space.and_then(|space| spaces.get(space).ok()) else {
        return;
    };
    let Some(mut config) = config.iter_mut().next() else {
        return;
    };
    let inner = config.bypass_change_detection();
    let path = trigger.event().payload.path.trim();
    let Some(key) = SpaceKey(space_id.0.clone()).find_key(&inner.spaces) else {
        return;
    };
    let Some(overrides) = inner.spaces.get_mut(&key) else {
        return;
    };
    let Some(in_use) = overrides
        .projects
        .iter()
        .find(|p| p.in_use() == path || p.path == path)
        .map(|p| p.in_use().to_string())
    else {
        return;
    };
    if overrides.active_project.as_deref() != Some(in_use.as_str()) {
        overrides.active_project = Some(in_use);
        config.set_changed();
        saves.write(SettingsSaveRequest);
    }
}

fn project_forget(
    trigger: On<vmux_ecs::UiEvent<ProjectForgetRequest>>,
    active: FocusedSpace,
    scope: WindowScope,
    spaces: Query<&SpaceId, With<Space>>,
    mut config: Query<&mut SpaceConfig>,
    mut saves: MessageWriter<SettingsSaveRequest>,
) {
    let webview = trigger.event().page;
    let space = if webview == Entity::PLACEHOLDER {
        active.entity()
    } else {
        scope.current_space(webview)
    };
    let Some(space_id) = space.and_then(|space| spaces.get(space).ok()) else {
        return;
    };
    let Some(mut config) = config.iter_mut().next() else {
        return;
    };
    let inner = config.bypass_change_detection();
    let changed = SpaceKey(space_id.0.clone())
        .find_key(&inner.spaces)
        .and_then(|key| inner.spaces.get_mut(&key))
        .is_some_and(|overrides| overrides.forget_project(trigger.event().payload.path.trim()));
    if changed {
        config.set_changed();
        saves.write(SettingsSaveRequest);
    }
}

fn open_requested_form(
    views: Query<Entity, (With<Spaces>, With<PageReady>)>,
    pending: Query<(), With<OpenSpaceForm>>,
    parents: Query<&ChildOf>,
    mut commands: Commands,
) {
    for view in &views {
        let mut current = view;
        loop {
            if pending.contains(current) {
                commands.entity(current).remove::<OpenSpaceForm>();
                commands.trigger(vmux_ecs::UiEvent {
                    page: view,
                    payload: SpaceFormOpenRequest::default(),
                });
                break;
            }
            let Ok(parent) = parents.get(current) else {
                break;
            };
            current = parent.parent();
        }
    }
}

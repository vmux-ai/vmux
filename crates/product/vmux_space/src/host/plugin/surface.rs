use std::collections::BTreeMap;
use std::env;
use std::time::{SystemTime, UNIX_EPOCH};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use vmux_cef::prelude::{Browsers, can_emit_to};
use vmux_contract::layout::projection::{SpaceFormProjection, SpacesProjection};
use vmux_contract::layout::space::{FocusedSpace, Space, SpaceHierarchy, SpaceId};
use vmux_contract::layout::surface::LayoutCef;
use vmux_contract::layout::tab::Tab;
use vmux_contract::layout::window::{Main, WindowHierarchy, WindowScope};
use vmux_ecs::page::PageReady;
use vmux_ecs::ui::UiIpcReady;
use vmux_ecs::{UiEvent, UiPageReady, UiState, UiStateWrite};
use vmux_manifest::settings::{SettingsDocument, SettingsSaveRequest};
use vmux_profile::ActiveProfileQuery;

use crate::event::{
    ProjectActivateRequest, ProjectForgetRequest, SpaceFormCloseRequest, SpaceFormInputRequest,
    SpaceFormOpenRequest, SpaceFormRegenerateRequest, SpaceFormState, SpaceRow, SpacesListEvent,
    SpacesUiState,
};
use crate::settings::{SpaceConfig, SpaceKey, StartupDir};

use super::super::spaces::{SpaceSelection, Spaces, SpacesPageSnapshot};
use super::SpaceListRow;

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
            .add_systems(
                Update,
                (sync_rows, ApplyDeferred, broadcast_spaces_to_views).chain(),
            );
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

#[derive(Component, Default, Clone, PartialEq, Eq)]
struct MainSpaceRows(Vec<SpaceRow>);

#[derive(Component, Default, Clone, PartialEq, Eq)]
struct FallbackSpaceRows(Vec<SpaceRow>);

fn reset_sent(
    trigger: On<UiPageReady>,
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
    trigger: On<UiEvent<SpaceFormOpenRequest>>,
    names: Query<&Name, With<Space>>,
    mut commands: Commands,
) {
    let suggestion = if trigger.event().payload.space_id.is_none() {
        let start = SystemTime::now()
            .duration_since(UNIX_EPOCH)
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
    trigger: On<UiEvent<SpaceFormInputRequest>>,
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
    trigger: On<UiEvent<SpaceFormRegenerateRequest>>,
    names: Query<&Name, With<Space>>,
    mut forms: Query<&mut SpaceForm>,
    mut commands: Commands,
) {
    let Ok(mut form) = forms.get_mut(trigger.event().page) else {
        return;
    };
    let start = SystemTime::now()
        .duration_since(UNIX_EPOCH)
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

fn close_form(trigger: On<UiEvent<SpaceFormCloseRequest>>, mut commands: Commands) {
    commands
        .entity(trigger.event().page)
        .remove::<SpaceForm>()
        .insert(SpaceFormProjection(SpaceFormState::default()));
    commands.trigger(UiStateWrite::<SpacesUiState>::from_event(
        trigger.event().page,
        &SpaceFormState::default(),
    ));
}

fn sync_rows(
    mains: Query<(Entity, Option<&MainSpaceRows>), With<Main>>,
    fallback: Query<(Entity, &FallbackSpaceRows)>,
    spaces: Query<SpaceListRow, With<Space>>,
    tabs: Query<(), With<Tab>>,
    config: Query<&SpaceConfig>,
    settings_document: Query<&SettingsDocument>,
    profiles: Query<ActiveProfileQuery>,
    mut commands: Commands,
) {
    let empty = BTreeMap::new();
    let configured_spaces = config.iter().next().map_or(&empty, |c| &c.spaces);
    let global_dir = settings_document
        .iter()
        .next()
        .and_then(|doc| doc.values.get("terminal"))
        .and_then(|terminal| terminal.get("startup_dir"))
        .and_then(serde_json::Value::as_str);
    let profile_name = profiles
        .single()
        .ok()
        .map_or("Personal", |current| current.name.as_str());
    let home = env::home_dir();
    let build_rows = |main: Option<Entity>| -> Vec<SpaceRow> {
        let mut rows: Vec<(u32, SpaceRow)> = Vec::new();
        for row in &spaces {
            let local = main.is_none_or(|main| row.parent.parent() == main);
            let local_tab_count = row
                .children
                .map(|children| {
                    children
                        .iter()
                        .filter(|entity| tabs.contains(*entity))
                        .count()
                })
                .unwrap_or_default() as u32;
            let offline_only = row.offline_mode.is_some_and(|mode| mode.0)
                || SpaceKey::try_from((&SpaceKey(row.id.0.clone()), configured_spaces))
                    .ok()
                    .and_then(|key| configured_spaces.get(&key.0))
                    .is_some_and(|overrides| overrides.offline_only);
            if let Some((existing_order, existing_row)) = rows
                .iter_mut()
                .find(|(_, existing)| existing.id == row.id.0)
            {
                *existing_order =
                    (*existing_order).min(row.order.map(|order| order.0).unwrap_or(u32::MAX));
                existing_row.offline_only |= offline_only;
                if local {
                    existing_row.is_active = row.active;
                    existing_row.tab_count = local_tab_count;
                }
                continue;
            }
            let startup_dir =
                StartupDir::try_from((configured_spaces, global_dir, &row.id.0, None))
                    .ok()
                    .map(|dir| {
                        if let Some(home) = &home
                            && let Ok(relative) = dir.path.strip_prefix(home)
                        {
                            return format!("~/{}", relative.to_string_lossy());
                        }
                        dir.path.to_string_lossy().to_string()
                    })
                    .unwrap_or_default();
            rows.push((
                row.order.map(|order| order.0).unwrap_or(u32::MAX),
                SpaceRow {
                    id: row.id.0.clone(),
                    name: row.name.to_string(),
                    profile: profile_name.to_string(),
                    is_active: local && row.active,
                    tab_count: if local { local_tab_count } else { 0 },
                    startup_dir,
                    offline_only,
                },
            ));
        }
        rows.sort_by_key(|(order, _)| *order);
        rows.into_iter().map(|(_, row)| row).collect()
    };
    for (main, existing) in &mains {
        let next = build_rows(Some(main));
        if !existing.is_some_and(|current| current.0 == next) {
            commands.entity(main).insert(MainSpaceRows(next));
        }
    }
    let next_fallback = build_rows(None);
    match fallback.iter().next() {
        Some((entity, current)) => {
            if current.0 != next_fallback {
                commands
                    .entity(entity)
                    .insert(FallbackSpaceRows(next_fallback));
            }
        }
        None => {
            commands.spawn((
                Name::new("Space rows fallback"),
                FallbackSpaceRows(next_fallback),
            ));
        }
    }
}

fn broadcast_spaces_to_views(
    mut views: Query<
        (
            Entity,
            Option<&mut SpaceSelection>,
            Option<&SpacesPageSnapshot>,
            Has<SpacesListSent>,
            Has<UiIpcReady>,
            Has<LayoutCef>,
            Has<UiState<SpacesUiState>>,
        ),
        (With<PageReady>, Or<(With<Spaces>, With<LayoutCef>)>),
    >,
    mains: Query<(Entity, &MainSpaceRows), With<Main>>,
    fallback: Query<&FallbackSpaceRows>,
    hierarchy: WindowHierarchy,
    browsers: Option<NonSend<Browsers>>,
    mut commands: Commands,
) {
    let fallback_rows = fallback.iter().next().map(|rows| rows.0.as_slice());
    for (entity, selection, snapshot, sent, surface_ready, is_layout, is_spaces_ui) in &mut views {
        let projected = hierarchy
            .get(entity)
            .and_then(|window| {
                mains
                    .iter()
                    .find(|(main, _)| hierarchy.get(*main) == Some(window))
                    .map(|(_, rows)| rows.0.clone())
            })
            .or_else(|| fallback_rows.map(<[SpaceRow]>::to_vec))
            .unwrap_or_default();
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
                .is_some_and(|browsers| can_emit_to(browsers, &entity));
        if !can_emit {
            continue;
        }
        if is_layout {
            commands
                .entity(entity)
                .insert(SpacesProjection(payload.clone()));
        }
        if is_spaces_ui {
            commands.trigger(UiStateWrite::<SpacesUiState>::from_event(entity, &payload));
        }
        commands
            .entity(entity)
            .insert((SpacesListSent, SpacesPageSnapshot(payload)));
    }
}

fn project_activate(
    trigger: On<UiEvent<ProjectActivateRequest>>,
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
    let Ok(key) = SpaceKey::try_from((&SpaceKey(space_id.0.clone()), &inner.spaces)) else {
        return;
    };
    let Some(overrides) = inner.spaces.get_mut(&key.0) else {
        return;
    };
    let Some(in_use) = overrides
        .projects
        .iter()
        .find(|p| p.as_ref() == path || p.path == path)
        .map(|p| p.as_ref().to_string())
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
    trigger: On<UiEvent<ProjectForgetRequest>>,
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
    let target = trigger.event().payload.path.trim();
    let changed = SpaceKey::try_from((&SpaceKey(space_id.0.clone()), &inner.spaces))
        .ok()
        .and_then(|key| inner.spaces.get_mut(&key.0))
        .is_some_and(|overrides| {
            let Some(at) = overrides
                .projects
                .iter()
                .position(|p| p.as_ref() == target || p.path == target)
            else {
                return false;
            };
            let removed = overrides.projects.remove(at);
            if overrides
                .active_project
                .as_deref()
                .is_some_and(|a| a == removed.as_ref() || a == removed.path)
            {
                overrides.active_project =
                    overrides.projects.first().map(|p| p.as_ref().to_string());
            }
            true
        });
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
                commands.trigger(UiEvent {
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

use std::collections::{BTreeMap, HashSet};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::layout::space::{FocusedSpace, Space, SpaceBundle, SpaceId, SpaceOfflineMode};
use vmux_contract::layout::stack::{FocusedStack, Stack, StackBundle};
use vmux_contract::layout::tab::Tab;
use vmux_contract::layout::window::{FocusedWindow, Main, WindowHierarchy, WindowHost};
use vmux_contract::layout::{TabLayoutSpawnContent, TabLayoutSpawnRequest};
use vmux_ecs::page::{PageManifest, StartupPage};
use vmux_ecs::{
    ActivateRequest, Active, DomainSet, LastActivatedAt, Order, PageMetadata, PageOpenRequest,
    PageOpenTarget, PipelinePlugin, RenameRequest, UiEvent,
};
use vmux_manifest::settings::{SettingsDocument, SettingsSaveRequest};

use crate::event::{
    SpaceAttachRequest, SpaceCreateRequest, SpaceDeleteRequest, SpaceOfflineModeRequest,
    SpaceOpenPageRequest, SpaceRenameRequest,
};
use crate::settings::{GlobalStartupUrl, SpaceConfig, SpaceKey, StartupDir};

use super::spawn::SpawnSpace;
use super::surface::OpenSpaceForm;
use super::{OpenRequest, SpaceListRow, SpacePlugin, ToggleOfflineRequest};

pub(super) struct SpaceLifecyclePlugin;

impl Plugin for SpaceLifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
            .add_message::<OpenRequest>()
            .add_message::<ToggleOfflineRequest>()
            .add_message::<SpaceOfflineModeRequest>()
            .add_message::<TabLayoutSpawnRequest>()
            .add_observer(attach)
            .add_observer(create)
            .add_observer(delete)
            .add_observer(prune_deleted_settings)
            .add_observer(rehome_deleted_mains)
            .add_observer(spawn_startup_tab)
            .add_observer(open_page)
            .add_observer(rename)
            .add_observer(set_offline_mode)
            .add_systems(
                Update,
                (open_in_new, toggle_offline).in_set(DomainSet::Domain),
            );
    }
}

#[derive(Event)]
struct SpaceDeleted {
    space_id: String,
    fallback: (String, String, u32),
    affected_mains: Vec<Entity>,
}

#[derive(Event)]
struct SpawnSpaceStartupTab {
    space_id: String,
    space: Entity,
    window: Entity,
}

fn spawn_startup_tab(
    trigger: On<SpawnSpaceStartupTab>,
    config: Query<&SpaceConfig>,
    settings_document: Query<&SettingsDocument>,
    global_url: Query<&GlobalStartupUrl>,
    startup_pages: Query<&PageManifest, With<StartupPage>>,
    mut layout_requests: MessageWriter<TabLayoutSpawnRequest>,
) {
    let event = trigger.event();
    let empty = BTreeMap::new();
    let spaces = config.iter().next().map_or(&empty, |c| &c.spaces);
    let global_dir = settings_document
        .iter()
        .next()
        .and_then(|doc| doc.values.get("terminal"))
        .and_then(|terminal| terminal.get("startup_dir"))
        .and_then(serde_json::Value::as_str);
    let global_url_str = global_url.iter().next().map_or("", |u| u.0.as_str());
    let startup_page = startup_pages.single().ok().map_or("", |page| page.url);
    let startup_dir = StartupDir::try_from((spaces, global_dir, &event.space_id, None))
        .ok()
        .map(|dir| dir.path);
    let url = GlobalStartupUrl::from((
        &SpaceKey(event.space_id.clone()),
        spaces,
        global_url_str,
        startup_page,
    ))
    .0;
    let content = if url.is_empty() {
        TabLayoutSpawnContent::default()
    } else {
        TabLayoutSpawnContent::from((url, None))
    };
    layout_requests.write(TabLayoutSpawnRequest {
        space: event.space,
        primary_window: event.window,
        name: None,
        startup_dir,
        content,
        clear_pending_stack: true,
        focus: true,
        retire_tab: None,
    });
}

fn rename(
    trigger: On<UiEvent<SpaceRenameRequest>>,
    spaces: Query<(Entity, &SpaceId), With<Space>>,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    for (entity, id) in &spaces {
        if id.0 != request.space_id {
            continue;
        }
        commands.trigger(RenameRequest {
            entity,
            name: request.name.clone(),
        });
    }
}

fn set_offline_mode(
    trigger: On<UiEvent<SpaceOfflineModeRequest>>,
    mut spaces: Query<(&SpaceId, &mut SpaceOfflineMode), With<Space>>,
    mut settings: Query<&mut SpaceConfig>,
    mut saves: MessageWriter<SettingsSaveRequest>,
) {
    let request = &trigger.event().payload;
    for (id, mut mode) in &mut spaces {
        if id.0 == request.space_id && mode.0 != request.offline_only {
            mode.0 = request.offline_only;
        }
    }
    let Some(mut settings) = settings.iter_mut().next() else {
        return;
    };
    let existing = settings
        .spaces
        .keys()
        .find(|key| key.eq_ignore_ascii_case(&request.space_id))
        .cloned()
        .unwrap_or_else(|| request.space_id.clone());
    let entry = settings.spaces.entry(existing).or_default();
    if entry.offline_only != request.offline_only {
        entry.offline_only = request.offline_only;
        saves.write(SettingsSaveRequest);
    }
}

fn toggle_offline(
    mut reader: PopulatedMessageReader<ToggleOfflineRequest>,
    focused: FocusedSpace,
    mut requests: MessageWriter<SpaceOfflineModeRequest>,
) {
    for _ in reader.read() {
        let Some(space_id) = focused.id() else {
            continue;
        };
        requests.write(SpaceOfflineModeRequest {
            space_id: space_id.to_string(),
            offline_only: !focused.offline_only(),
        });
    }
}

fn open_page(
    trigger: On<UiEvent<SpaceOpenPageRequest>>,
    mains_and_hosts: Query<(Entity, Has<Main>, Option<&WindowHost>)>,
    focused: FocusedWindow,
    hierarchy: WindowHierarchy,
    focus: FocusedStack,
    mut spawn_requests: Option<MessageWriter<PageOpenRequest>>,
    stacks: Query<(Entity, &PageMetadata), With<Stack>>,
    mut commands: Commands,
) {
    let Some(window) = mains_and_hosts
        .get(trigger.event().page)
        .ok()
        .and_then(|(_, _, host)| host.map(|host| host.0))
        .or_else(|| focused.entity())
    else {
        return;
    };
    if !mains_and_hosts
        .iter()
        .any(|(entity, is_main, _)| is_main && hierarchy.get(entity) == Some(window))
    {
        return;
    }
    if let Some((existing, _)) = stacks.iter().find(|(stack, metadata)| {
        metadata.url == SpacePlugin::manifest().url && hierarchy.get(*stack) == Some(window)
    }) {
        if trigger.event().payload.create {
            commands.entity(existing).insert(OpenSpaceForm);
        }
        commands.trigger(ActivateRequest { entity: existing });
        return;
    }
    let Some(pane) = focus.as_deref().and_then(|focus| focus.pane) else {
        return;
    };
    let Some(spawn_requests) = spawn_requests.as_mut() else {
        return;
    };
    let mut stack = commands.spawn((
        StackBundle::default(),
        LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ChildOf(pane),
    ));
    if trigger.event().payload.create {
        stack.insert(OpenSpaceForm);
    }
    let stack = stack.id();
    spawn_requests.write(PageOpenRequest {
        target: PageOpenTarget::Stack(stack),
        url: SpacePlugin::manifest().url.to_string(),
        request_id: None,
    });
}

fn delete(
    trigger: On<UiEvent<SpaceDeleteRequest>>,
    spaces: Query<SpaceListRow, With<Space>>,
    mains: Query<Entity, With<Main>>,
    host_windows: Query<&WindowHost>,
    focused: FocusedWindow,
    hierarchy: WindowHierarchy,
    mut commands: Commands,
) {
    let Some(window) = host_windows
        .get(trigger.event().page)
        .ok()
        .map(|host| host.0)
        .or_else(|| focused.entity())
        .filter(|window| {
            mains
                .iter()
                .any(|main| hierarchy.get(main) == Some(*window))
        })
    else {
        return;
    };
    let _ = window;
    let id = trigger.event().payload.space_id.as_str();
    let logical_ids: HashSet<&str> = spaces.iter().map(|row| row.id.0.as_str()).collect();
    if logical_ids.len() <= 1 {
        return;
    }
    let Some(fallback) = spaces
        .iter()
        .filter(|row| row.id.0 != id)
        .min_by_key(|row| row.order.map_or(u32::MAX, |order| order.0))
        .map(|row| {
            (
                row.id.0.clone(),
                row.name.to_string(),
                row.order.map_or(u32::MAX, |order| order.0),
            )
        })
    else {
        return;
    };
    let mut affected_mains = Vec::new();
    for row in &spaces {
        if row.id.0 != id {
            continue;
        }
        if !affected_mains.contains(&row.parent.parent()) {
            affected_mains.push(row.parent.parent());
        }
        commands.entity(row.entity).despawn();
    }
    if affected_mains.is_empty() {
        return;
    }
    commands.trigger(SpaceDeleted {
        space_id: id.to_owned(),
        fallback,
        affected_mains,
    });
}

fn prune_deleted_settings(
    trigger: On<SpaceDeleted>,
    mut settings: Query<&mut SpaceConfig>,
    mut saves: Option<MessageWriter<SettingsSaveRequest>>,
) {
    let id = trigger.event().space_id.as_str();
    if let Some(mut settings) = settings.iter_mut().next()
        && let Some(key) = settings
            .spaces
            .keys()
            .find(|existing| existing.eq_ignore_ascii_case(id))
            .cloned()
    {
        settings.spaces.remove(&key);
        if let Some(saves) = saves.as_mut() {
            saves.write(SettingsSaveRequest);
        }
    }
}

fn rehome_deleted_mains(
    trigger: On<SpaceDeleted>,
    spaces: Query<SpaceListRow, With<Space>>,
    tabs: Query<(Entity, Option<&LastActivatedAt>, &ChildOf), With<Tab>>,
    hierarchy: WindowHierarchy,
    mut commands: Commands,
) {
    let deleted = trigger.event();
    let id = deleted.space_id.as_str();
    for &affected_main in &deleted.affected_mains {
        for row in &spaces {
            if row.parent.parent() == affected_main && row.active && row.id.0 != id {
                commands.entity(row.entity).remove::<Active>();
            }
        }
        if let Some(target) = spaces
            .iter()
            .filter(|row| row.id.0 != id && row.parent.parent() == affected_main)
            .min_by_key(|row| row.order.map(|order| order.0).unwrap_or(u32::MAX))
        {
            commands
                .entity(target.entity)
                .insert((Active, LastActivatedAt(vmux_ecs::UnixMillis::now().0)));
            if let Some((tab, _, _)) = tabs
                .iter()
                .filter(|(_, _, parent)| parent.parent() == target.entity)
                .max_by_key(|(_, timestamp, _)| timestamp.map_or(0, |ts| ts.0))
            {
                commands
                    .entity(tab)
                    .insert(LastActivatedAt(vmux_ecs::UnixMillis::now().0));
            } else if let Some(affected_window) = hierarchy.get(affected_main) {
                commands.trigger(SpawnSpaceStartupTab {
                    space_id: target.id.0.clone(),
                    space: target.entity,
                    window: affected_window,
                });
            }
            continue;
        }
        let Some(affected_window) = hierarchy.get(affected_main) else {
            continue;
        };
        let space = commands
            .spawn((
                SpaceId(deleted.fallback.0.clone()),
                Name::new(deleted.fallback.1.clone()),
                Order(deleted.fallback.2),
                Active,
                LastActivatedAt(vmux_ecs::UnixMillis::now().0),
                SpaceBundle::default(),
                ChildOf(affected_main),
            ))
            .id();
        commands.trigger(SpawnSpaceStartupTab {
            space_id: deleted.fallback.0.clone(),
            space,
            window: affected_window,
        });
    }
}

fn attach(
    trigger: On<UiEvent<SpaceAttachRequest>>,
    spaces: Query<SpaceListRow, With<Space>>,
    tabs: Query<(Entity, Option<&LastActivatedAt>, &ChildOf), With<Tab>>,
    mains: Query<Entity, With<Main>>,
    host_windows: Query<&WindowHost>,
    focused: FocusedWindow,
    hierarchy: WindowHierarchy,
    mut commands: Commands,
) {
    let Some(window) = host_windows
        .get(trigger.event().page)
        .ok()
        .map(|host| host.0)
        .or_else(|| focused.entity())
    else {
        return;
    };
    let Some(main) = mains
        .iter()
        .find(|main| hierarchy.get(*main) == Some(window))
    else {
        return;
    };
    let id = trigger.event().payload.space_id.as_str();
    let local = spaces
        .iter()
        .find(|row| row.id.0 == id && row.parent.parent() == main);
    let Some(local) = local else {
        let Some(template) = spaces
            .iter()
            .filter(|row| row.id.0 == id)
            .min_by_key(|row| row.order.map_or(u32::MAX, |order| order.0))
            .map(|row| {
                (
                    row.id.0.clone(),
                    row.name.to_string(),
                    row.order.map_or(u32::MAX, |order| order.0),
                )
            })
        else {
            return;
        };
        for row in &spaces {
            if row.parent.parent() == main && row.active {
                commands.entity(row.entity).remove::<Active>();
            }
        }
        let space = commands
            .spawn((
                SpaceId(template.0.clone()),
                Name::new(template.1),
                Order(template.2),
                Active,
                LastActivatedAt(vmux_ecs::UnixMillis::now().0),
                SpaceBundle::default(),
                ChildOf(main),
            ))
            .id();
        commands.trigger(SpawnSpaceStartupTab {
            space_id: template.0,
            space,
            window,
        });
        return;
    };
    if local.active {
        return;
    }
    for row in &spaces {
        if row.parent.parent() == main && row.active {
            commands.entity(row.entity).remove::<Active>();
        }
    }
    commands
        .entity(local.entity)
        .insert((Active, LastActivatedAt(vmux_ecs::UnixMillis::now().0)));
    if let Some((tab, _, _)) = tabs
        .iter()
        .filter(|(_, _, parent)| parent.parent() == local.entity)
        .max_by_key(|(_, timestamp, _)| timestamp.map_or(0, |ts| ts.0))
    {
        commands
            .entity(tab)
            .insert(LastActivatedAt(vmux_ecs::UnixMillis::now().0));
    } else {
        commands.trigger(SpawnSpaceStartupTab {
            space_id: id.to_owned(),
            space: local.entity,
            window,
        });
    }
}

fn create(
    trigger: On<UiEvent<SpaceCreateRequest>>,
    mains: Query<Entity, With<Main>>,
    host_windows: Query<&WindowHost>,
    focused: FocusedWindow,
    hierarchy: WindowHierarchy,
    mut commands: Commands,
) {
    let Some(window) = host_windows
        .get(trigger.event().page)
        .ok()
        .map(|h| h.0)
        .or_else(|| focused.entity())
    else {
        return;
    };
    let Some(main) = mains.iter().find(|m| hierarchy.get(*m) == Some(window)) else {
        return;
    };
    commands.queue(SpawnSpace {
        window,
        main,
        requested_name: trigger.event().payload.name.trim().to_string(),
        default_startup: None,
        requested_url: None,
    });
}

fn open_in_new(
    mut reader: PopulatedMessageReader<OpenRequest>,
    mains: Query<Entity, With<Main>>,
    focused: FocusedWindow,
    hierarchy: WindowHierarchy,
    startup_pages: Query<&PageManifest, With<StartupPage>>,
    mut commands: Commands,
) {
    let default_startup = startup_pages.single().ok().map_or("", |page| page.url);
    for request in reader.read() {
        let Some(window) = focused.entity() else {
            continue;
        };
        let Some(main) = mains.iter().find(|m| hierarchy.get(*m) == Some(window)) else {
            continue;
        };
        commands.queue(SpawnSpace {
            window,
            main,
            requested_name: String::new(),
            default_startup: Some(default_startup),
            requested_url: request.url.clone(),
        });
    }
}

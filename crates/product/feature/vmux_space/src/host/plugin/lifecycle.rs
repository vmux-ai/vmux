use std::collections::HashSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::layout::space::{
    EffectiveStartupDir, FocusedSpace, Space, SpaceBundle, SpaceId, SpaceOfflineMode,
};
use vmux_ecs::layout::stack::{FocusedStack, Stack};
use vmux_ecs::layout::tab::Tab;
use vmux_ecs::layout::{TabLayoutSpawnContent, TabLayoutSpawnRequest};
use vmux_ecs::page::{PageManifest, StartupPage};
use vmux_ecs::{
    ActivateRequest, Active, DomainSet, EffectiveStartupUrl, LastActivatedAt, Order, PageMetadata,
    PageOpenRequest, PageOpenTarget, PipelinePlugin, RenameRequest, UiEvent,
};
use vmux_feature::settings::SettingsSaveRequest;

use crate::settings::{SpaceConfig, SpaceConfigRead};

use super::super::identity::SpaceIdentity;
use super::surface::OpenSpaceForm;
use super::{OpenRequest, SpaceListRow, SpacePlugin, SpaceWindow, ToggleOfflineRequest};
use crate::event::{
    SpaceAttachRequest, SpaceCreateRequest, SpaceDeleteRequest, SpaceOfflineModeRequest,
    SpaceOpenPageRequest, SpaceRenameRequest,
};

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
            .add_observer(open_page)
            .add_observer(rename)
            .add_observer(set_offline_mode)
            .add_systems(
                Update,
                (handle_open_in_new, handle_toggle_offline).in_set(DomainSet::Domain),
            );
    }
}

#[derive(SystemParam)]
struct SpaceGraph<'w, 's> {
    spaces: Query<
        'w,
        's,
        (
            Entity,
            &'static SpaceId,
            Has<Active>,
            Option<&'static Order>,
            &'static ChildOf,
        ),
        With<Space>,
    >,
    rows: Query<'w, 's, SpaceListRow, With<Space>>,
    tabs: Query<'w, 's, (Entity, Option<&'static LastActivatedAt>, &'static ChildOf), With<Tab>>,
}

impl SpaceGraph<'_, '_> {
    fn view_template(&self, id: &str, matching: bool) -> Option<(String, String, u32)> {
        let mut selected: Option<(String, String, u32)> = None;
        for row in &self.rows {
            if (row.id.0 == id) != matching {
                continue;
            }
            let order = row.order.map(|order| order.0).unwrap_or(u32::MAX);
            if selected.as_ref().is_some_and(|current| current.2 <= order) {
                continue;
            }
            selected = Some((row.id.0.clone(), row.name.to_string(), order));
        }
        selected
    }

    fn template_bundle(&self, template: &(String, String, u32), main: Entity) -> impl Bundle {
        (
            SpaceId(template.0.clone()),
            Name::new(template.1.clone()),
            Order(template.2),
            Active,
            LastActivatedAt::now(),
            SpaceBundle::default(),
            ChildOf(main),
        )
    }

    fn template_layout_request(
        &self,
        space_id: &str,
        space: Entity,
        window: Entity,
        settings: &SpaceConfigRead,
        startup_page: &str,
    ) -> TabLayoutSpawnRequest {
        let startup_dir = settings.startup_dir(space_id);
        let url = settings.startup_url(space_id, startup_page);
        let content = if url.is_empty() {
            TabLayoutSpawnContent::startup_url_or_prompt()
        } else {
            TabLayoutSpawnContent::url(url, None)
        };
        TabLayoutSpawnRequest {
            space,
            primary_window: window,
            name: None,
            startup_dir,
            content,
            clear_pending_stack: true,
            focus: true,
            retire_tab: None,
        }
    }

    fn bump_tab(&self, space: Entity, commands: &mut Commands) -> bool {
        if let Some((tab, _, _)) = self
            .tabs
            .iter()
            .filter(|(_, _, parent)| parent.parent() == space)
            .max_by_key(|(_, timestamp, _)| timestamp.map_or(0, |ts| ts.0))
        {
            commands.entity(tab).insert(LastActivatedAt::now());
            return true;
        }
        false
    }

    fn deactivate_in_main(&self, main: Entity, skip_id: Option<&str>, commands: &mut Commands) {
        for (entity, space_id, active, _, parent) in &self.spaces {
            if parent.parent() == main && active && skip_id != Some(space_id.0.as_str()) {
                commands.entity(entity).remove::<Active>();
            }
        }
    }
}

#[derive(Event)]
struct SpaceDeleted {
    space_id: String,
    fallback: (String, String, u32),
    affected_mains: Vec<Entity>,
}

fn rename(trigger: On<UiEvent<SpaceRenameRequest>>, graph: SpaceGraph, mut commands: Commands) {
    let request = &trigger.event().payload;
    for (entity, id, _, _, _) in &graph.spaces {
        if id.0 != request.space_id {
            continue;
        }
        commands.trigger(RenameRequest::new(entity, request.name.clone()));
    }
}

fn set_offline_mode(
    trigger: On<UiEvent<SpaceOfflineModeRequest>>,
    mut spaces: Query<(&SpaceId, &mut SpaceOfflineMode), With<Space>>,
    settings: Option<ResMut<SpaceConfig>>,
    mut saves: MessageWriter<SettingsSaveRequest>,
) {
    let request = &trigger.event().payload;
    for (id, mut mode) in &mut spaces {
        if id.0 == request.space_id && mode.0 != request.offline_only {
            mode.0 = request.offline_only;
        }
    }
    let Some(mut settings) = settings else {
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

fn handle_toggle_offline(
    mut reader: MessageReader<ToggleOfflineRequest>,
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
    space_window: SpaceWindow,
    focus: FocusedStack,
    mut spawn_requests: Option<MessageWriter<PageOpenRequest>>,
    stacks: Query<(Entity, &PageMetadata), With<Stack>>,
    mut commands: Commands,
) {
    let Some((window, _)) = space_window.for_webview(trigger.event().page) else {
        return;
    };
    if let Some((existing, _)) = stacks.iter().find(|(stack, metadata)| {
        metadata.url == SpacePlugin::manifest().url
            && space_window.window_of(*stack) == Some(window)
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
    let mut stack = commands.spawn((Stack::bundle(), LastActivatedAt::now(), ChildOf(pane)));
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
    graph: SpaceGraph,
    space_window: SpaceWindow,
    mut commands: Commands,
) {
    if space_window.for_webview(trigger.event().page).is_none() {
        return;
    }
    let id = trigger.event().payload.space_id.as_str();
    let logical_ids: HashSet<&str> = graph
        .spaces
        .iter()
        .map(|(_, id, _, _, _)| id.0.as_str())
        .collect();
    if logical_ids.len() <= 1 {
        return;
    }
    let Some(fallback) = graph.view_template(id, false) else {
        return;
    };
    let mut affected_mains = Vec::new();
    for (entity, space_id, _, _, parent) in &graph.spaces {
        if space_id.0 != id {
            continue;
        }
        if !affected_mains.contains(&parent.parent()) {
            affected_mains.push(parent.parent());
        }
        commands.entity(entity).despawn();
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
    mut settings: Option<ResMut<SpaceConfig>>,
    mut saves: Option<MessageWriter<SettingsSaveRequest>>,
) {
    let id = trigger.event().space_id.as_str();
    if let Some(settings) = settings.as_mut()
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
    graph: SpaceGraph,
    space_window: SpaceWindow,
    mut layout_requests: MessageWriter<TabLayoutSpawnRequest>,
    settings: SpaceConfigRead,
    startup_pages: Query<&PageManifest, With<StartupPage>>,
    mut commands: Commands,
) {
    let deleted = trigger.event();
    let id = deleted.space_id.as_str();
    let startup_page = startup_pages.single().ok().map_or("", |page| page.url);
    for &affected_main in &deleted.affected_mains {
        graph.deactivate_in_main(affected_main, Some(id), &mut commands);
        if let Some((target_entity, target_id, _, _, _)) = graph
            .spaces
            .iter()
            .filter(|(_, space_id, _, _, parent)| {
                space_id.0 != id && parent.parent() == affected_main
            })
            .min_by_key(|(_, _, _, order, _)| order.map(|order| order.0).unwrap_or(u32::MAX))
        {
            commands
                .entity(target_entity)
                .insert((Active, LastActivatedAt::now()));
            if !graph.bump_tab(target_entity, &mut commands)
                && let Some(affected_window) = space_window.window_of(affected_main)
            {
                layout_requests.write(graph.template_layout_request(
                    &target_id.0,
                    target_entity,
                    affected_window,
                    &settings,
                    startup_page,
                ));
            }
            continue;
        }
        let Some(affected_window) = space_window.window_of(affected_main) else {
            continue;
        };
        let space = commands
            .spawn(graph.template_bundle(&deleted.fallback, affected_main))
            .id();
        layout_requests.write(graph.template_layout_request(
            &deleted.fallback.0,
            space,
            affected_window,
            &settings,
            startup_page,
        ));
    }
}

fn attach(
    trigger: On<UiEvent<SpaceAttachRequest>>,
    graph: SpaceGraph,
    space_window: SpaceWindow,
    mut layout_requests: MessageWriter<TabLayoutSpawnRequest>,
    settings: SpaceConfigRead,
    startup_pages: Query<&PageManifest, With<StartupPage>>,
    mut commands: Commands,
) {
    let Some((window, main)) = space_window.for_webview(trigger.event().page) else {
        return;
    };
    let default_startup = startup_pages.single().ok().map_or("", |page| page.url);
    let id = trigger.event().payload.space_id.as_str();
    let local = graph
        .spaces
        .iter()
        .find(|(_, space_id, _, _, parent)| space_id.0 == id && parent.parent() == main);
    let Some((entity, _, is_active, _, _)) = local else {
        let Some(template) = graph.view_template(id, true) else {
            return;
        };
        graph.deactivate_in_main(main, None, &mut commands);
        let space = commands.spawn(graph.template_bundle(&template, main)).id();
        layout_requests.write(graph.template_layout_request(
            &template.0,
            space,
            window,
            &settings,
            default_startup,
        ));
        return;
    };
    if is_active {
        return;
    }
    graph.deactivate_in_main(main, None, &mut commands);
    commands
        .entity(entity)
        .insert((Active, LastActivatedAt::now()));
    if !graph.bump_tab(entity, &mut commands) {
        layout_requests.write(graph.template_layout_request(
            id,
            entity,
            window,
            &settings,
            default_startup,
        ));
    }
}

fn create(
    trigger: On<UiEvent<SpaceCreateRequest>>,
    identity: SpaceIdentity,
    graph: SpaceGraph,
    space_window: SpaceWindow,
    mut layout_requests: MessageWriter<TabLayoutSpawnRequest>,
    settings: SpaceConfigRead,
    mut commands: Commands,
) {
    let Some((window, main)) = space_window.for_webview(trigger.event().page) else {
        return;
    };
    let requested_name = trigger.event().payload.name.trim();
    let name = if requested_name.is_empty() {
        identity.suggested(&[])
    } else {
        requested_name.to_string()
    };
    let id = identity.unique(&name).0;
    graph.deactivate_in_main(main, None, &mut commands);
    let space = commands
        .spawn((
            SpaceId(id.clone()),
            Name::new(id.clone()),
            Order::END,
            Active,
            LastActivatedAt::now(),
            SpaceBundle::default(),
            ChildOf(main),
        ))
        .id();
    let startup_dir = settings.startup_dir(&id);
    layout_requests.write(TabLayoutSpawnRequest {
        space,
        primary_window: window,
        name: None,
        startup_dir,
        content: TabLayoutSpawnContent::url(SpacePlugin::manifest().url, None),
        clear_pending_stack: true,
        focus: true,
        retire_tab: None,
    });
}

fn handle_open_in_new(
    mut reader: MessageReader<OpenRequest>,
    identity: SpaceIdentity,
    graph: SpaceGraph,
    space_window: SpaceWindow,
    settings: SpaceConfigRead,
    startup_pages: Query<&PageManifest, With<StartupPage>>,
    mut layout_requests: MessageWriter<TabLayoutSpawnRequest>,
    mut commands: Commands,
) {
    let default_startup = startup_pages.single().ok().map_or("", |page| page.url);
    for request in reader.read() {
        let Some((window, main)) = space_window.focused() else {
            continue;
        };

        let name = identity.suggested(&[]);
        let id = identity.unique(&name).0;
        graph.deactivate_in_main(main, None, &mut commands);
        let space = commands
            .spawn((
                SpaceId(id.clone()),
                Name::new(id.clone()),
                Order::END,
                Active,
                LastActivatedAt::now(),
                SpaceBundle::default(),
                ChildOf(main),
            ))
            .id();
        let startup_dir = settings.startup_dir(&id);
        let startup_url = settings.startup_url(&id, default_startup);
        commands.entity(space).insert((
            EffectiveStartupDir(startup_dir.clone()),
            EffectiveStartupUrl(startup_url.clone()),
        ));
        let content = request
            .url
            .as_deref()
            .filter(|url| !url.is_empty())
            .map(|url| TabLayoutSpawnContent::url(url, None))
            .or_else(|| {
                (!startup_url.is_empty()).then(|| TabLayoutSpawnContent::url(&startup_url, None))
            })
            .unwrap_or_else(TabLayoutSpawnContent::startup_url_or_prompt);
        layout_requests.write(TabLayoutSpawnRequest {
            space,
            primary_window: window,
            name: None,
            startup_dir,
            content,
            clear_pending_stack: true,
            focus: true,
            retire_tab: None,
        });
    }
}

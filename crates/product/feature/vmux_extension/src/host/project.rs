use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::SystemParam;
use bevy_window::prelude::*;
use bevy_window::{PrimaryWindow, WindowPosition};
use std::collections::HashMap;
use vmux_cef::prelude::HostWindow;
use vmux_contract::browser::PopupWebview;
use vmux_contract::layout::space::Space;
use vmux_contract::layout::stack::{FocusedStack, Stack};
use vmux_contract::layout::surface::Loading;
use vmux_contract::layout::tab::Tab;
use vmux_ecs::{LastActivatedAt, Order, PageMetadata, PipelinePlugin, PresentSet};
use vmux_flex::prelude::Visibility;

use super::bridge_page::ExtensionBridgeWebview;
use super::model::{
    ExtensionIdSequence, ExtensionModel, ExtensionModelEvent, ExtensionPopup, ExtensionTabId,
    ExtensionTabSnapshot, ExtensionWindowId,
};
use candidate::{PageCandidate, ProjectedTab, WindowCandidate};

mod candidate;
mod popups;

#[derive(Message)]
struct ProjectedModel(ExtensionModel);

pub(crate) struct ExtensionProjectPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ExtensionProjectionSet;

impl Plugin for ExtensionProjectPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
            .add_message::<ExtensionModelEvent>()
            .add_message::<ProjectedModel>()
            .add_systems(Startup, spawn_model)
            .add_systems(
                PostUpdate,
                (
                    assign_ids,
                    bevy_ecs::schedule::ApplyDeferred,
                    rebuild_model,
                    commit_model,
                )
                    .chain()
                    .in_set(ExtensionProjectionSet)
                    .in_set(PresentSet::ProjectUi),
            );
    }
}

#[derive(SystemParam)]
pub(super) struct ProjectionData<'w, 's> {
    pub(super) focused_window: vmux_contract::layout::window::FocusedWindow<'w, 's>,
    pub(super) windows: Query<
        'w,
        's,
        (
            Entity,
            &'static Window,
            &'static ExtensionWindowId,
            Has<PrimaryWindow>,
        ),
    >,
    spaces: Query<'w, 's, (Entity, Option<&'static Order>), With<Space>>,
    hierarchy: Query<
        'w,
        's,
        (
            Option<&'static Children>,
            Option<&'static ChildOf>,
            Option<&'static Order>,
            Has<Tab>,
            Has<Stack>,
            Option<&'static HostWindow>,
            Has<Loading>,
        ),
    >,
    pages: Query<
        'w,
        's,
        (
            Entity,
            &'static PageMetadata,
            &'static ExtensionTabId,
            Option<&'static LastActivatedAt>,
            Option<&'static vmux_ecs::PageIdentity>,
            Has<ExtensionBridgeWebview>,
            Has<Loading>,
        ),
    >,
    popups: Query<
        'w,
        's,
        (
            &'static PageMetadata,
            &'static ExtensionTabId,
            &'static ExtensionWindowId,
        ),
        With<ExtensionPopup>,
    >,
    pub(super) browser_popups: Query<
        'w,
        's,
        (
            &'static PageMetadata,
            &'static ExtensionTabId,
            &'static HostWindow,
            &'static Visibility,
            Has<Loading>,
        ),
        (With<PopupWebview>, Without<ExtensionPopup>),
    >,
}

fn spawn_model(mut commands: Commands) {
    commands.spawn((ExtensionModel::default(), ExtensionIdSequence::default()));
}

fn assign_ids(
    windows: Query<Entity, (With<Window>, Without<ExtensionWindowId>)>,
    tabs: Query<
        Entity,
        (
            Or<(With<Stack>, With<ExtensionPopup>, With<PopupWebview>)>,
            With<PageMetadata>,
            Without<ExtensionTabId>,
        ),
    >,
    mut sequence: Single<&mut ExtensionIdSequence>,
    mut commands: Commands,
) {
    for entity in &windows {
        let id = ExtensionWindowId(sequence.next_window);
        sequence.next_window += 1;
        commands.entity(entity).insert(id);
    }
    for entity in &tabs {
        let id = ExtensionTabId(sequence.next_tab);
        sequence.next_tab += 1;
        commands.entity(entity).insert(id);
    }
}

fn rebuild_model(
    projection: ProjectionData,
    focused_stack: FocusedStack,
    current: Single<&ExtensionModel>,
    mut projected: MessageWriter<ProjectedModel>,
) {
    let previous = (*current).clone();
    let focused_stack = focused_stack.as_ref().and_then(|focused| focused.stack);
    let windows = projection.windows();
    let primary_window = windows
        .iter()
        .find(|window| window.primary)
        .or_else(|| windows.first())
        .map(|window| window.entity);
    let pages = projection.pages();

    let (projected_windows, projected_tabs, mut tabs) = {
        let window_ids = windows
            .iter()
            .map(|window| (window.entity, window.id))
            .collect::<HashMap<_, _>>();
        let projected_windows = windows
            .iter()
            .map(|window| window.snapshot(window_ids[&window.entity]))
            .collect::<Vec<_>>();
        let mut indices = HashMap::<i32, u32>::new();
        let mut projected_tabs = Vec::with_capacity(pages.len());
        let mut tabs = Vec::with_capacity(pages.len());
        for page in pages {
            let Some(window_entity) = page
                .host_window
                .filter(|entity| window_ids.contains_key(entity))
                .or(primary_window)
            else {
                continue;
            };
            let window_id = window_ids[&window_entity];
            let index = indices.entry(window_id).or_default();
            projected_tabs.push(ProjectedTab {
                entity: page.entity,
                window_id,
                tab_id: page.id,
                activated_at: page.activated_at,
            });
            tabs.push(page.snapshot(window_id, *index));
            *index += 1;
        }
        (projected_windows, projected_tabs, tabs)
    };

    ProjectedTab::select_active(&previous, focused_stack, &projected_tabs, &mut tabs);
    for (metadata, id, window_id) in &projection.popups {
        tabs.push(ExtensionTabSnapshot {
            id: id.0,
            window_id: window_id.0,
            index: 0,
            active: false,
            highlighted: false,
            pinned: false,
            url: metadata.url.clone(),
            title: metadata.title.clone(),
            status: "complete".into(),
        });
    }
    let mut windows = projected_windows;
    projection.append_browser_popups(&mut windows, &mut tabs);
    projected.write(ProjectedModel(ExtensionModel { windows, tabs }));
}

fn commit_model(
    mut incoming: PopulatedMessageReader<ProjectedModel>,
    mut current: Single<&mut ExtensionModel>,
    mut events: MessageWriter<ExtensionModelEvent>,
) {
    for ProjectedModel(next) in incoming.read() {
        let old_windows: HashMap<_, _> = current.windows.iter().map(|w| (w.id, w)).collect();
        let new_windows: HashMap<_, _> = next.windows.iter().map(|w| (w.id, w)).collect();
        let old_tabs: HashMap<_, _> = current.tabs.iter().map(|t| (t.id, t)).collect();
        let new_tabs: HashMap<_, _> = next.tabs.iter().map(|t| (t.id, t)).collect();
        for old in &current.windows {
            if !new_windows.contains_key(&old.id) {
                events.write(ExtensionModelEvent::WindowRemoved { window_id: old.id });
            }
        }
        for new in &next.windows {
            match old_windows.get(&new.id) {
                None => {
                    events.write(ExtensionModelEvent::WindowCreated(new.clone()));
                }
                Some(old)
                    if (old.left, old.top, old.width, old.height)
                        != (new.left, new.top, new.width, new.height) =>
                {
                    events.write(ExtensionModelEvent::WindowBoundsChanged(new.clone()));
                }
                Some(_) => {}
            }
        }
        let old_focused = current
            .windows
            .iter()
            .find(|w| w.focused)
            .map_or(-1, |w| w.id);
        let new_focused = next.windows.iter().find(|w| w.focused).map_or(-1, |w| w.id);
        if old_focused != new_focused {
            events.write(ExtensionModelEvent::WindowFocusChanged {
                window_id: new_focused,
            });
        }
        for old in &current.tabs {
            if !new_tabs.contains_key(&old.id) {
                events.write(ExtensionModelEvent::TabRemoved {
                    tab_id: old.id,
                    window_id: old.window_id,
                });
            }
        }
        for new in &next.tabs {
            match old_tabs.get(&new.id) {
                None => {
                    events.write(ExtensionModelEvent::TabCreated(new.clone()));
                }
                Some(old) if *old != new => {
                    events.write(ExtensionModelEvent::TabUpdated {
                        old: (*old).clone(),
                        new: new.clone(),
                    });
                }
                Some(_) => {}
            }
            if new.active && !old_tabs.get(&new.id).is_some_and(|old| old.active) {
                events.write(ExtensionModelEvent::TabActivated {
                    tab_id: new.id,
                    window_id: new.window_id,
                });
            }
        }
        if **current != *next {
            **current = next.clone();
        }
    }
}

impl ProjectionData<'_, '_> {
    fn windows(&self) -> Vec<WindowCandidate> {
        let mut windows = self
            .windows
            .iter()
            .map(|(entity, window, id, primary)| {
                let scale = window.resolution.scale_factor().max(f32::EPSILON);
                let (left, top) = match window.position {
                    WindowPosition::At(position) => (
                        (position.x as f32 / scale).round() as i32,
                        (position.y as f32 / scale).round() as i32,
                    ),
                    _ => (0, 0),
                };
                WindowCandidate {
                    entity,
                    id: id.0,
                    primary,
                    focused: window.focused,
                    left,
                    top,
                    width: window.resolution.width().round() as i32,
                    height: window.resolution.height().round() as i32,
                }
            })
            .collect::<Vec<_>>();
        windows.sort_by_key(|window| (!window.primary, window.entity.to_bits()));
        windows
    }

    fn pages(&self) -> Vec<PageCandidate<'_>> {
        let mut spaces = self
            .spaces
            .iter()
            .map(|(entity, order)| (order.map_or(u32::MAX, |order| order.0), entity))
            .collect::<Vec<_>>();
        spaces.sort_by_key(|(order, entity)| (*order, entity.to_bits()));
        let mut pages = Vec::new();
        for (_, space) in spaces {
            let Ok((Some(children), _, _, _, _, _, _)) = self.hierarchy.get(space) else {
                continue;
            };
            let mut tabs = children
                .iter()
                .filter_map(|entity| {
                    let Ok((_, _, order, is_tab, _, _, _)) = self.hierarchy.get(entity) else {
                        return None;
                    };
                    is_tab.then_some((order.map_or(u32::MAX, |order| order.0), entity))
                })
                .collect::<Vec<_>>();
            tabs.sort_by_key(|(order, entity)| (*order, entity.to_bits()));
            for (_, tab) in tabs {
                let mut stacks = Vec::new();
                self.collect_stacks(tab, &mut stacks);
                for stack in stacks {
                    if let Some(page) = self.page(stack) {
                        pages.push(page);
                    }
                }
            }
        }
        pages
    }

    fn collect_stacks(&self, entity: Entity, stacks: &mut Vec<Entity>) {
        let Ok((children, _, _, _, is_stack, _, _)) = self.hierarchy.get(entity) else {
            return;
        };
        if is_stack {
            stacks.push(entity);
            return;
        }
        if let Some(children) = children {
            for child in children.iter() {
                self.collect_stacks(child, stacks);
            }
        }
    }

    fn page(&self, entity: Entity) -> Option<PageCandidate<'_>> {
        let (_, metadata, id, activated, identity, is_bridge, loading) =
            self.pages.get(entity).ok()?;
        if is_bridge || !PageCandidate::visible_url(&metadata.url) {
            return None;
        }
        let child_loading = self
            .hierarchy
            .get(entity)
            .ok()
            .and_then(|(children, _, _, _, _, _, _)| children)
            .is_some_and(|children| {
                children.iter().any(|child| {
                    self.hierarchy
                        .get(child)
                        .is_ok_and(|(_, _, _, _, _, _, loading)| loading)
                })
            });
        Some(PageCandidate {
            entity,
            id: id.0,
            host_window: self.host_window(entity),
            activated_at: activated.map_or(0, |activated| activated.0),
            url: metadata.url.as_str(),
            title: PageCandidate::title(metadata, identity),
            status: if loading || child_loading {
                "loading"
            } else {
                "complete"
            },
        })
    }

    fn host_window(&self, entity: Entity) -> Option<Entity> {
        let (children, _, _, _, _, host, _) = self.hierarchy.get(entity).ok()?;
        if let Some(host) = host {
            return Some(host.0);
        }
        if let Some(host) = children
            .into_iter()
            .flat_map(|children| children.iter())
            .find_map(|child| {
                self.hierarchy
                    .get(child)
                    .ok()
                    .and_then(|(_, _, _, _, _, host, _)| host)
            })
        {
            return Some(host.0);
        }
        let mut current = entity;
        while let Some(parent) = self
            .hierarchy
            .get(current)
            .ok()
            .and_then(|(_, parent, _, _, _, _, _)| parent)
            .map(Relationship::get)
        {
            if let Ok((_, _, _, _, _, Some(host), _)) = self.hierarchy.get(parent) {
                return Some(host.0);
            }
            current = parent;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::bridge::BridgeAuthorization;
    use crate::host::manager_page::popup;
    use crate::host::method::{ExtensionCall, ExtensionResponse};
    use crate::host::tabs::ExtensionTabsPlugin;
    use crate::host::windows::{CloseExtensionWindowRequest, ExtensionWindowsPlugin};
    use crate::protocol::{ApiRequest, ExtensionCallerContext};
    use serde_json::json;
    use vmux_contract::layout::stack::{ActiveStack, CloseStackRequest, LocalActiveStackBundle};

    #[test]
    fn a_visible_browser_popup_is_the_autofill_target_and_hiding_it_restores_the_content_tab() {
        let mut app = App::new();
        app.add_plugins(ExtensionProjectPlugin);
        let window = app
            .world_mut()
            .spawn((
                Window {
                    focused: false,
                    ..Default::default()
                },
                PrimaryWindow,
                vmux_ecs::Active,
            ))
            .id();
        let space = app.world_mut().spawn(Space).id();
        let tab = app.world_mut().spawn((Tab::default(), ChildOf(space))).id();
        let stack = app
            .world_mut()
            .spawn((
                Stack::default(),
                HostWindow(window),
                ChildOf(tab),
                PageMetadata {
                    url: "https://example.com/".into(),
                    ..Default::default()
                },
            ))
            .id();
        app.world_mut()
            .spawn(LocalActiveStackBundle::from(ActiveStack {
                stack: Some(stack),
                ..Default::default()
            }));
        let popup = app
            .world_mut()
            .spawn((
                PopupWebview,
                HostWindow(window),
                Visibility::Visible,
                PageMetadata {
                    url: "https://github.com/login/device".into(),
                    ..Default::default()
                },
            ))
            .id();
        app.update();
        {
            let world = app.world_mut();
            let model = world.query::<&ExtensionModel>().single(world).unwrap();
            let active: Vec<_> = model.tabs.iter().filter(|tab| tab.active).collect();
            assert_eq!(active.len(), 1);
            assert_eq!(active[0].url, "https://github.com/login/device");
            assert!(model.windows[0].focused);
        }
        app.world_mut().entity_mut(popup).insert(Visibility::Hidden);
        app.update();
        let world = app.world_mut();
        let model = world.query::<&ExtensionModel>().single(world).unwrap();
        assert_eq!(model.tabs.len(), 1);
        assert_eq!(model.tabs[0].url, "https://example.com/");
        assert!(model.tabs[0].active);
    }

    #[test]
    fn authentication_popup_is_searchable_for_close_without_becoming_the_active_content_tab() {
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let url =
            format!("chrome-extension://{id}/popup/index.html?singleActionPopout=fido#/fido2");
        let mut app = App::new();
        app.add_plugins((
            crate::host::method::ExtensionMethodRuntimePlugin,
            ExtensionProjectPlugin,
            ExtensionTabsPlugin,
            ExtensionWindowsPlugin,
        ))
        .add_message::<popup::OpenRequest>()
        .add_message::<popup::CloseRequest>()
        .add_message::<vmux_contract::OpenRequest>()
        .add_message::<CloseStackRequest>();
        let window = app
            .world_mut()
            .spawn((
                Window {
                    focused: true,
                    ..Default::default()
                },
                PrimaryWindow,
            ))
            .id();
        let space = app.world_mut().spawn(Space).id();
        let tab = app.world_mut().spawn((Tab::default(), ChildOf(space))).id();
        let stack = app
            .world_mut()
            .spawn((
                Stack::default(),
                PageMetadata {
                    url: "https://accounts.google.com/".into(),
                    ..Default::default()
                },
                HostWindow(window),
                ChildOf(tab),
            ))
            .id();
        app.world_mut()
            .spawn(LocalActiveStackBundle::from(ActiveStack {
                stack: Some(stack),
                ..Default::default()
            }));
        app.update();
        let caller = ExtensionCallerContext::ServiceWorker {
            extension_id: id.into(),
            context_id: "worker".into(),
            url: None,
        };
        let authorization = BridgeAuthorization {
            permissions: ["tabs".to_string()].into(),
            ..Default::default()
        };
        let dispatch = |app: &mut App, request: ApiRequest| -> serde_json::Value {
            let entity = app
                .world_mut()
                .spawn(ExtensionCall {
                    extension_id: id.into(),
                    session_id: 1,
                    request,
                    authorization: authorization.clone(),
                    conformance_enabled: false,
                    send_to_bridge: false,
                })
                .id();
            app.update();
            let result = app
                .world()
                .get::<ExtensionResponse>(entity)
                .unwrap()
                .0
                .clone()
                .unwrap();
            app.world_mut().entity_mut(entity).despawn();
            result
        };
        let created = dispatch(
            &mut app,
            ApiRequest {
                request_id: "create".into(),
                namespace: "windows".into(),
                method: "create".into(),
                arguments: json!([{ "type": "popup", "url": url }]),
                caller_context: caller.clone(),
            },
        );
        let window_id = created["id"].as_i64().unwrap() as i32;
        let popup = app
            .world_mut()
            .spawn((
                ExtensionPopup {
                    owner: window,
                    extension_id: id.into(),
                },
                ExtensionWindowId(window_id),
                PageMetadata {
                    url: url.clone(),
                    ..Default::default()
                },
            ))
            .id();
        app.update();
        let active = dispatch(
            &mut app,
            ApiRequest {
                request_id: "active".into(),
                namespace: "tabs".into(),
                method: "query".into(),
                arguments: json!([{ "active": true, "currentWindow": true }]),
                caller_context: caller.clone(),
            },
        );
        assert_eq!(active.as_array().unwrap().len(), 1);
        assert_eq!(active[0]["url"], "https://accounts.google.com/");
        let popouts = dispatch(
            &mut app,
            ApiRequest {
                request_id: "popouts".into(),
                namespace: "tabs".into(),
                method: "query".into(),
                arguments: json!([{ "url": format!("chrome-extension://{id}/popup/index.html*") }]),
                caller_context: caller.clone(),
            },
        );
        assert_eq!(popouts.as_array().unwrap().len(), 1);
        assert_eq!(popouts[0]["windowId"], window_id);
        let populated = dispatch(
            &mut app,
            ApiRequest {
                request_id: "populated".into(),
                namespace: "windows".into(),
                method: "get".into(),
                arguments: json!([window_id, { "populate": true }]),
                caller_context: caller.clone(),
            },
        );
        assert_eq!(populated["tabs"].as_array().unwrap().len(), 1);
        assert_eq!(populated["tabs"][0]["id"], popouts[0]["id"]);
        dispatch(
            &mut app,
            ApiRequest {
                request_id: "close".into(),
                namespace: "windows".into(),
                method: "remove".into(),
                arguments: json!([popouts[0]["windowId"]]),
                caller_context: caller,
            },
        );
        let close = app
            .world_mut()
            .resource_mut::<Messages<CloseExtensionWindowRequest>>()
            .drain()
            .next()
            .unwrap();
        assert_eq!(close.window_id, Some(window_id));
        app.world_mut().despawn(popup);
        app.update();
        let model = app
            .world_mut()
            .query::<&ExtensionModel>()
            .single(app.world())
            .unwrap()
            .clone();
        assert_eq!(model.tabs.len(), 1);
        assert!(model.tabs[0].active);
    }

    #[test]
    fn filters_extension_visible_urls() {
        assert!(PageCandidate::visible_url("https://example.com/"));
        assert!(PageCandidate::visible_url("http://example.com/"));
        assert!(PageCandidate::visible_url(
            "chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/popup.html"
        ));
        assert!(!PageCandidate::visible_url("vmux://terminal/"));
        assert!(!PageCandidate::visible_url("file:///Users/x/notes.md"));
    }
}

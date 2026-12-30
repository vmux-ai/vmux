use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_window::prelude::*;
use bevy_window::{PrimaryWindow, WindowPosition};
use std::collections::HashMap;
use vmux_cef::prelude::HostWindow;
use vmux_contract::browser::PopupWebview;
use vmux_contract::layout::space::Space;
use vmux_contract::layout::stack::{FocusedStack, Stack};
use vmux_contract::layout::surface::Loading;
use vmux_contract::layout::tab::Tab;
use vmux_ecs::{LastActivatedAt, Order, PageIdentity, PageMetadata, PipelinePlugin, PresentSet};

use super::bridge_page::ExtensionBridgeWebview;
use super::model::{
    ExtensionIdSequence, ExtensionModel, ExtensionModelEvent, ExtensionPopup, ExtensionTabId,
    ExtensionTabSnapshot, ExtensionWindowId, ExtensionWindowSnapshot,
};
use candidate::{
    ActiveTabSelection, PageCandidate, PageTitle, ProjectedTab, VisiblePageUrl, WindowCandidate,
};

mod candidate;
mod popups;

#[derive(Message)]
struct CollectedPage {
    entity: Entity,
    id: i32,
    host_window: Option<Entity>,
    activated_at: i64,
    url: String,
    title: String,
    loading: bool,
}

#[derive(Message)]
pub(super) struct DraftExtensionModel(pub(super) ExtensionModel);

#[derive(Message)]
pub(super) struct ProjectedModel(pub(super) ExtensionModel);

pub(crate) struct ExtensionProjectPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ExtensionProjectionSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum ProjectPhase {
    Draft,
    Popups,
    Commit,
}

impl Plugin for ExtensionProjectPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((PipelinePlugin, popups::PopupProjectPlugin))
            .add_message::<ExtensionModelEvent>()
            .add_message::<CollectedPage>()
            .add_message::<DraftExtensionModel>()
            .add_message::<ProjectedModel>()
            .configure_sets(
                PostUpdate,
                (
                    ProjectPhase::Draft,
                    ProjectPhase::Popups,
                    ProjectPhase::Commit,
                )
                    .chain()
                    .in_set(ExtensionProjectionSet)
                    .in_set(PresentSet::ProjectUi),
            )
            .add_systems(Startup, spawn_model)
            .add_systems(
                PostUpdate,
                (assign_ids, ApplyDeferred, collect_pages, rebuild_model)
                    .chain()
                    .in_set(ProjectPhase::Draft),
            );
    }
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

fn collect_pages(
    spaces_query: Query<(Entity, Option<&Order>), With<Space>>,
    hierarchy: Query<(
        Option<&Children>,
        Option<&ChildOf>,
        Option<&Order>,
        Has<Tab>,
        Has<Stack>,
        Option<&HostWindow>,
        Has<Loading>,
    )>,
    pages_query: Query<(
        Entity,
        &PageMetadata,
        &ExtensionTabId,
        Option<&LastActivatedAt>,
        Option<&PageIdentity>,
        Has<ExtensionBridgeWebview>,
        Has<Loading>,
    )>,
    mut collected: MessageWriter<CollectedPage>,
) {
    let mut spaces = spaces_query
        .iter()
        .map(|(entity, order)| (order.map_or(u32::MAX, |order| order.0), entity))
        .collect::<Vec<_>>();
    spaces.sort_by_key(|(order, entity)| (*order, entity.to_bits()));
    for (_, space) in spaces {
        let Ok((Some(children), ..)) = hierarchy.get(space) else {
            continue;
        };
        let mut space_tabs = children
            .iter()
            .filter_map(|entity| {
                let (_, _, order, is_tab, ..) = hierarchy.get(entity).ok()?;
                is_tab.then_some((order.map_or(u32::MAX, |order| order.0), entity))
            })
            .collect::<Vec<_>>();
        space_tabs.sort_by_key(|(order, entity)| (*order, entity.to_bits()));
        for (_, tab) in space_tabs {
            let mut dfs = vec![tab];
            while let Some(node) = dfs.pop() {
                let Ok((node_children, _, _, _, is_stack, host, _)) = hierarchy.get(node) else {
                    continue;
                };
                if !is_stack {
                    if let Some(children) = node_children {
                        dfs.extend(children.iter().rev());
                    }
                    continue;
                }
                let Ok((_, meta, id, act, ident, is_bridge, loading)) = pages_query.get(node)
                else {
                    continue;
                };
                if is_bridge || !bool::from(VisiblePageUrl(&meta.url)) {
                    continue;
                }
                let child_loading = node_children.is_some_and(|cs| {
                    cs.iter()
                        .any(|c| hierarchy.get(c).is_ok_and(|(_, _, _, _, _, _, l)| l))
                });
                let mut host_window = host.map(|h| h.0).or_else(|| {
                    node_children.into_iter().flatten().find_map(|c| {
                        hierarchy
                            .get(*c)
                            .ok()
                            .and_then(|(_, _, _, _, _, h, _)| h.map(|h| h.0))
                    })
                });
                let mut walk = node;
                while host_window.is_none()
                    && let Some(parent) = hierarchy
                        .get(walk)
                        .ok()
                        .and_then(|(_, p, ..)| p)
                        .map(Relationship::get)
                {
                    host_window = hierarchy
                        .get(parent)
                        .ok()
                        .and_then(|(_, _, _, _, _, h, _)| h.map(|h| h.0));
                    walk = parent;
                }
                collected.write(CollectedPage {
                    entity: node,
                    id: id.0,
                    host_window,
                    activated_at: act.map_or(0, |a| a.0),
                    url: meta.url.clone(),
                    title: PageTitle::from((meta, ident)).0.to_string(),
                    loading: loading || child_loading,
                });
            }
        }
    }
}

fn rebuild_model(
    windows_query: Query<(Entity, &Window, &ExtensionWindowId, Has<PrimaryWindow>)>,
    focused_stack: FocusedStack,
    current: Single<&ExtensionModel>,
    mut collected: MessageReader<CollectedPage>,
    mut draft: MessageWriter<DraftExtensionModel>,
) {
    let previous = (*current).clone();
    let focused_stack = focused_stack.as_ref().and_then(|focused| focused.stack);
    let mut windows = windows_query
        .iter()
        .map(|(entity, window, id, primary)| {
            let scale = window.resolution.scale_factor().max(f32::EPSILON);
            let (left, top) = match window.position {
                WindowPosition::At(pos) => (
                    (pos.x as f32 / scale).round() as i32,
                    (pos.y as f32 / scale).round() as i32,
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
    let primary_window = windows
        .iter()
        .find(|window| window.primary)
        .or_else(|| windows.first())
        .map(|window| window.entity);
    let window_ids = windows
        .iter()
        .map(|window| (window.entity, window.id))
        .collect::<HashMap<_, _>>();
    let projected_windows = windows
        .iter()
        .map(|window| ExtensionWindowSnapshot::from((window, window_ids[&window.entity])))
        .collect::<Vec<_>>();
    let mut indices = HashMap::<i32, u32>::new();
    let mut projected_tabs = Vec::new();
    let mut tabs = Vec::new();
    for page in collected.read() {
        let Some(window_entity) = page
            .host_window
            .filter(|entity| window_ids.contains_key(entity))
            .or(primary_window)
        else {
            continue;
        };
        let window_id = window_ids[&window_entity];
        let index = indices.entry(window_id).or_default();
        let candidate = PageCandidate {
            id: page.id,
            url: page.url.as_str(),
            title: page.title.as_str(),
            status: if page.loading { "loading" } else { "complete" },
        };
        projected_tabs.push(ProjectedTab {
            entity: page.entity,
            window_id,
            tab_id: page.id,
            activated_at: page.activated_at,
        });
        tabs.push(ExtensionTabSnapshot::from((candidate, window_id, *index)));
        *index += 1;
    }
    let () = From::from(ActiveTabSelection {
        previous: &previous,
        focused_stack,
        projected: &projected_tabs,
        tabs: &mut tabs,
    });
    draft.write(DraftExtensionModel(ExtensionModel {
        windows: projected_windows,
        tabs,
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::bridge::BridgeAuthorization;
    use crate::host::manager_page::popup;
    use crate::host::method::{ExtensionCall, ExtensionMethodRuntimePlugin, ExtensionResponse};
    use crate::host::tabs::ExtensionTabsPlugin;
    use crate::host::windows::{CloseExtensionWindowRequest, ExtensionWindowsPlugin};
    use crate::protocol::{ApiRequest, ExtensionCallerContext};
    use serde_json::json;
    use vmux_contract::layout::stack::{ActiveStack, CloseStackRequest, LocalActiveStackBundle};
    use vmux_flex::prelude::Visibility;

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
            ExtensionMethodRuntimePlugin,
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
        assert!(bool::from(VisiblePageUrl("https://example.com/")));
        assert!(bool::from(VisiblePageUrl("http://example.com/")));
        assert!(bool::from(VisiblePageUrl(
            "chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/popup.html"
        )));
        assert!(!bool::from(VisiblePageUrl("vmux://terminal/")));
        assert!(!bool::from(VisiblePageUrl("file:///Users/x/notes.md")));
    }
}

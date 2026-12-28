use bevy_ecs::prelude::*;
use serde_json::{Map, Value};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionWindowSnapshot {
    pub id: i32,
    pub focused: bool,
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub incognito: bool,
    #[serde(rename = "type")]
    pub window_type: String,
    pub state: String,
    pub always_on_top: bool,
}

impl ExtensionWindowSnapshot {
    pub(crate) fn fallback(id: i32) -> Self {
        Self {
            id,
            focused: true,
            left: 0,
            top: 0,
            width: 1920,
            height: 1080,
            incognito: false,
            window_type: "normal".into(),
            state: "normal".into(),
            always_on_top: false,
        }
    }

    pub(crate) fn disclosed_value(
        &self,
        tabs: Vec<ExtensionTabSnapshot>,
        populate: bool,
        request: &crate::protocol::ApiRequest,
        authorization: &super::bridge::BridgeAuthorization,
    ) -> Value {
        let mut object = Map::new();
        object.insert("id".into(), self.id.into());
        object.insert("focused".into(), self.focused.into());
        object.insert("left".into(), self.left.into());
        object.insert("top".into(), self.top.into());
        object.insert("width".into(), self.width.into());
        object.insert("height".into(), self.height.into());
        object.insert("incognito".into(), self.incognito.into());
        object.insert("type".into(), self.window_type.clone().into());
        object.insert("state".into(), self.state.clone().into());
        object.insert("alwaysOnTop".into(), self.always_on_top.into());
        if populate {
            let mut entries = Vec::with_capacity(tabs.len());
            for (index, tab) in tabs.into_iter().enumerate() {
                entries.push(tab.disclosed_value(self.id, index as u32, request, authorization));
            }
            object.insert("tabs".into(), Value::Array(entries));
        }
        Value::Object(object)
    }

    pub(crate) fn events_since(&self, after: &Self, none_id: i32) -> Vec<ExtensionModelEvent> {
        let mut events = Vec::new();
        if self.left != after.left
            || self.top != after.top
            || self.width != after.width
            || self.height != after.height
        {
            events.push(ExtensionModelEvent::WindowBoundsChanged(after.clone()));
        }
        if self.focused != after.focused {
            events.push(ExtensionModelEvent::WindowFocusChanged {
                window_id: if after.focused { after.id } else { none_id },
            });
        }
        events
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionTabSnapshot {
    pub id: i32,
    pub window_id: i32,
    pub index: u32,
    pub active: bool,
    pub highlighted: bool,
    pub pinned: bool,
    pub url: String,
    pub title: String,
    pub status: String,
}

impl ExtensionTabSnapshot {
    pub(crate) fn can_disclose_url(
        &self,
        request: &crate::protocol::ApiRequest,
        authorization: &super::bridge::BridgeAuthorization,
    ) -> bool {
        authorization.permissions.contains("tabs")
            || url::Url::parse(&self.url).is_ok_and(|url| {
                (url.scheme() == "chrome-extension"
                    && url.host_str() == Some(request.caller_context.extension_id()))
                    || authorization
                        .host_permissions
                        .iter()
                        .any(|pattern| pattern.matches(&url))
            })
    }

    pub(crate) fn disclosed_value(
        self,
        window_id: i32,
        index: u32,
        request: &crate::protocol::ApiRequest,
        authorization: &super::bridge::BridgeAuthorization,
    ) -> Value {
        let disclose = self.can_disclose_url(request, authorization);
        let mut object = Map::new();
        object.insert("id".into(), self.id.into());
        object.insert("windowId".into(), window_id.into());
        object.insert("index".into(), index.into());
        object.insert("active".into(), self.active.into());
        object.insert("highlighted".into(), self.highlighted.into());
        object.insert("pinned".into(), self.pinned.into());
        if disclose {
            object.insert("url".into(), self.url.into());
            object.insert("title".into(), self.title.into());
        }
        object.insert("status".into(), self.status.into());
        Value::Object(object)
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct ExtensionModel {
    pub windows: Vec<ExtensionWindowSnapshot>,
    pub tabs: Vec<ExtensionTabSnapshot>,
}

#[derive(Component)]
pub struct ExtensionIdSequence {
    pub(crate) next_window: i32,
    pub(crate) next_tab: i32,
}

impl Default for ExtensionIdSequence {
    fn default() -> Self {
        Self {
            next_window: 1,
            next_tab: 1,
        }
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExtensionWindowId(pub i32);

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExtensionTabId(pub i32);

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub(crate) struct VirtualWindowModelEvent {
    pub(crate) owner: String,
    pub(crate) event: ExtensionModelEvent,
}

#[derive(Message, Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
pub enum ExtensionModelEvent {
    WindowCreated(ExtensionWindowSnapshot),
    WindowRemoved {
        window_id: i32,
    },
    WindowFocusChanged {
        window_id: i32,
    },
    WindowBoundsChanged(ExtensionWindowSnapshot),
    TabCreated(ExtensionTabSnapshot),
    TabUpdated {
        old: ExtensionTabSnapshot,
        new: ExtensionTabSnapshot,
    },
    TabRemoved {
        tab_id: i32,
        window_id: i32,
    },
    TabActivated {
        tab_id: i32,
        window_id: i32,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::project::ExtensionProjectPlugin;
    use bevy_app::prelude::*;
    use bevy_ecs::message::Messages;
    use bevy_math::prelude::IVec2;
    use bevy_window::{PrimaryWindow, Window, WindowPosition};
    use vmux_contract::layout::pane::Pane;
    use vmux_contract::layout::space::Space;
    use vmux_contract::layout::stack::{ActiveStack, LocalActiveStackBundle, Stack};
    use vmux_contract::layout::tab::Tab;
    use vmux_ecs::LastActivatedAt;
    use vmux_ecs::{Order, PageMetadata};

    fn spawn_page(
        world: &mut World,
        pane: Entity,
        url: &str,
        title: &str,
        activated: i64,
    ) -> Entity {
        world
            .spawn((
                Stack::default(),
                PageMetadata {
                    title: title.into(),
                    url: url.into(),
                    ..Default::default()
                },
                LastActivatedAt(activated),
                ChildOf(pane),
            ))
            .id()
    }

    fn set_focus(app: &mut App, stack: Entity) {
        let world = app.world_mut();
        let mut query = world.query::<&mut ActiveStack>();
        if let Ok(mut focus) = query.single_mut(world) {
            focus.stack = Some(stack);
        } else {
            world.spawn(LocalActiveStackBundle::from(ActiveStack {
                stack: Some(stack),
                ..Default::default()
            }));
        }
    }

    #[test]
    fn projects_ordered_visible_pages_with_stable_ids_and_removals() {
        let mut app = App::new();
        app.add_plugins(ExtensionProjectPlugin);
        app.world_mut().spawn((
            Window {
                resolution: (1200, 800).into(),
                position: WindowPosition::At(IVec2::new(40, 60)),
                focused: true,
                ..Default::default()
            },
            PrimaryWindow,
        ));
        let space_two = app.world_mut().spawn((Space, Order(2))).id();
        let space_one = app.world_mut().spawn((Space, Order(1))).id();
        let tab_one = app
            .world_mut()
            .spawn((Tab::default(), Order(1), ChildOf(space_one)))
            .id();
        let pane_one = app.world_mut().spawn((Pane, ChildOf(tab_one))).id();
        let first = spawn_page(app.world_mut(), pane_one, "https://one.example/", "One", 1);
        let terminal = spawn_page(app.world_mut(), pane_one, "vmux://terminal/", "Terminal", 2);
        let tab_two = app
            .world_mut()
            .spawn((Tab::default(), Order(1), ChildOf(space_two)))
            .id();
        let pane_two = app.world_mut().spawn((Pane, ChildOf(tab_two))).id();
        let second = spawn_page(app.world_mut(), pane_two, "https://two.example/", "Two", 5);
        spawn_page(
            app.world_mut(),
            pane_two,
            "chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/popup.html",
            "Extension",
            4,
        );
        spawn_page(
            app.world_mut(),
            pane_two,
            "file:///Users/x/notes.md",
            "Internal",
            3,
        );
        set_focus(&mut app, second);

        app.update();

        let runtime = app
            .world()
            .iter_entities()
            .find(|entity| entity.contains::<ExtensionModel>())
            .unwrap()
            .id();
        let model = app.world().get::<ExtensionModel>(runtime).unwrap();
        assert_eq!(model.windows.len(), 1);
        assert_eq!(model.tabs.len(), 3);
        assert_eq!(
            model
                .tabs
                .iter()
                .map(|tab| tab.url.as_str())
                .collect::<Vec<_>>(),
            vec![
                "https://one.example/",
                "https://two.example/",
                "chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/popup.html",
            ]
        );
        assert_eq!(model.tabs.iter().filter(|tab| tab.active).count(), 1);
        assert!(!model.tabs.iter().any(|tab| tab.url.starts_with("vmux://")));
        assert!(!model.tabs.iter().any(|tab| tab.url.starts_with("cef://")));
        let first_id = model.tabs[0].id;
        let active_id = model.tabs.iter().find(|tab| tab.active).unwrap().id;

        set_focus(&mut app, terminal);
        app.update();
        assert_eq!(
            app.world()
                .get::<ExtensionModel>(runtime)
                .unwrap()
                .tabs
                .iter()
                .find(|tab| tab.active)
                .unwrap()
                .id,
            active_id
        );

        app.world_mut()
            .get_mut::<PageMetadata>(first)
            .unwrap()
            .title = "Updated".into();
        app.update();
        assert_eq!(
            app.world().get::<ExtensionModel>(runtime).unwrap().tabs[0].id,
            first_id
        );

        let mut cursor = app
            .world()
            .resource::<Messages<ExtensionModelEvent>>()
            .get_cursor();
        app.world_mut().entity_mut(first).despawn();
        app.update();
        let messages = app.world().resource::<Messages<ExtensionModelEvent>>();
        assert!(cursor.read(messages).any(|event| matches!(
            event,
            ExtensionModelEvent::TabRemoved { tab_id, .. } if *tab_id == first_id
        )));
    }
}
#[derive(Component)]
pub(super) struct ExtensionPopup {
    pub(super) owner: Entity,
    pub(super) extension_id: String,
}

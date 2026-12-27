use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_math::{IVec2, Vec2};
use bevy_reflect::Reflect;
use bevy_window::{PrimaryWindow, Window};
use vmux_ecs::Active;

use crate::TuiWindow;

use super::space::{CurrentSpace, Space, SpaceHierarchy};

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowHost(pub Entity);

#[derive(Component)]
pub struct VmuxWindow;

impl VmuxWindow {
    pub const PIXELS_PER_METER: f32 = 100.0;
    pub const SIDE_SHEET_TOP_PADDING_PX: f32 = 22.0;
    pub const WEBVIEW_Z_BASE: f32 = 0.01;
    pub const WEBVIEW_Z_MAIN: f32 = 0.018;
    pub const WEBVIEW_Z_HEADER: f32 = 0.022;
    pub const WEBVIEW_Z_SIDE_SHEET: f32 = 0.022;
    pub const WEBVIEW_Z_MODAL: f32 = 0.06;
}

#[derive(Component)]
pub struct Main;

#[derive(Component)]
pub struct MainColumn;

#[derive(Component, Reflect, Clone, Copy, Debug, Default, PartialEq)]
#[reflect(Component)]
#[type_path = "vmux_desktop::layout::window"]
pub struct WindowGeometry {
    pub fullscreen: bool,
    pub position: Option<IVec2>,
    pub size: Option<Vec2>,
}

#[derive(SystemParam)]
pub struct FocusedWindow<'w, 's> {
    windows: Query<'w, 's, (Entity, Ref<'static, Active>), (With<Window>, Without<TuiWindow>)>,
    primary: Query<'w, 's, Entity, (With<PrimaryWindow>, Without<TuiWindow>)>,
    all_windows: Query<'w, 's, Entity, (With<Window>, Without<TuiWindow>)>,
}

impl FocusedWindow<'_, '_> {
    pub fn entity(&self) -> Option<Entity> {
        self.windows.iter().next().map(|(entity, _)| entity)
    }

    pub fn primary(&self) -> Option<Entity> {
        self.primary.iter().next()
    }

    pub fn any(&self) -> Option<Entity> {
        self.all_windows.iter().next()
    }

    pub fn is_changed(&self) -> bool {
        self.windows.iter().any(|(_, active)| active.is_changed())
    }
}

#[derive(SystemParam)]
pub struct WindowHierarchy<'w, 's> {
    child_of: Query<'w, 's, &'static ChildOf>,
    host_windows: Query<'w, 's, &'static WindowHost>,
    windows: Query<'w, 's, (), (With<Window>, Without<TuiWindow>)>,
}

impl WindowHierarchy<'_, '_> {
    pub fn get(&self, entity: Entity) -> Option<Entity> {
        let mut current = entity;
        loop {
            if let Ok(host) = self.host_windows.get(current) {
                return Some(host.0);
            }
            current = self.child_of.get(current).ok()?.parent();
        }
    }

    pub fn is_empty(&self) -> bool {
        self.host_windows.is_empty()
    }

    pub fn is_window(&self, entity: Entity) -> bool {
        self.windows.contains(entity)
    }
}

#[derive(SystemParam)]
pub struct WindowScope<'w, 's> {
    hierarchy: WindowHierarchy<'w, 's>,
    spaces: Query<'w, 's, (Entity, Has<CurrentSpace>, Has<Active>), With<Space>>,
    space_hierarchy: SpaceHierarchy<'w, 's>,
}

impl WindowScope<'_, '_> {
    fn has_scoped_space(&self) -> bool {
        self.spaces
            .iter()
            .any(|(space, _, _)| self.hierarchy.get(space).is_some())
    }

    pub fn contains(&self, origin: Entity, candidate: Entity) -> bool {
        match (self.hierarchy.get(origin), self.hierarchy.get(candidate)) {
            (Some(origin), Some(candidate)) => origin == candidate,
            (None, None) => self.hierarchy.is_empty() && !self.has_scoped_space(),
            _ => false,
        }
    }

    pub fn current_space(&self, origin: Entity) -> Option<Entity> {
        if self.hierarchy.is_empty() && !self.has_scoped_space() {
            return self
                .spaces
                .iter()
                .find(|(_, current, _)| *current)
                .or_else(|| self.spaces.iter().find(|(_, _, active)| *active))
                .or_else(|| self.spaces.iter().next())
                .map(|(space, _, _)| space);
        }
        let window = self.hierarchy.get(origin)?;
        self.spaces
            .iter()
            .filter(|(space, _, _)| self.hierarchy.get(*space) == Some(window))
            .find(|(_, current, _)| *current)
            .or_else(|| {
                self.spaces
                    .iter()
                    .filter(|(space, _, _)| self.hierarchy.get(*space) == Some(window))
                    .find(|(_, _, active)| *active)
            })
            .map(|(space, _, _)| space)
    }

    pub fn contains_current_space(&self, origin: Entity, candidate: Entity) -> bool {
        if !self.has_scoped_space() && self.spaces.is_empty() {
            return self.contains(origin, candidate);
        }
        self.current_space(origin)
            .is_some_and(|space| self.space_hierarchy.get(candidate) == Some(space))
    }
}

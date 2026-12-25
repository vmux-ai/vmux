use std::path::{Path, PathBuf};

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_reflect::Reflect;
use vmux_flex::prelude::*;

use crate::page::{PageManifest, ResolvedStartupPageUrl, StartupPage};
use crate::{Active, CollectionView, EffectiveStartupUrl};

use super::pane::{Pane, PaneSplit};
use super::window::{FocusedWindow, WindowHierarchy};

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
#[type_path = "vmux_desktop::profile"]
#[cfg_attr(feature = "store", require(crate::store::Save))]
pub struct SpaceProfile {
    pub name: String,
}

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
#[type_path = "vmux_desktop::space"]
#[cfg_attr(feature = "store", require(crate::store::Save))]
#[require(
    SpaceId,
    CollectionView,
    EffectiveStartupDir,
    EffectiveStartupUrl,
    SpaceOfflineMode,
    SpaceProfile
)]
pub struct Space;

#[derive(Bundle)]
pub struct SpaceBundle {
    pub space: Space,
    pub node: Node,
    pub visibility: Visibility,
}

impl Default for SpaceBundle {
    fn default() -> Self {
        Self {
            space: Space,
            node: Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..Default::default()
            },
            visibility: Visibility::default(),
        }
    }
}

#[derive(Component, Reflect, Default, Clone, Debug, PartialEq, Eq, Hash)]
#[reflect(Component)]
#[type_path = "vmux_desktop::space"]
#[cfg_attr(feature = "store", require(crate::store::Save))]
pub struct SpaceId(pub String);

impl SpaceId {
    pub fn normalized(input: &str) -> Self {
        let mut segments = Vec::new();
        for segment in input.split('/') {
            let mut output = String::new();
            let mut pending_dash = false;
            for character in segment.chars().flat_map(char::to_lowercase) {
                if character.is_ascii_alphanumeric() {
                    if pending_dash && !output.is_empty() {
                        output.push('-');
                    }
                    output.push(character);
                    pending_dash = false;
                } else if !output.is_empty() {
                    pending_dash = true;
                }
            }
            if !output.is_empty() {
                segments.push(output);
            }
        }
        if segments.is_empty() {
            Self("space".into())
        } else {
            Self(segments.join("/"))
        }
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[component(storage = "SparseSet")]
pub struct CurrentSpace;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct EffectiveStartupDir(pub Option<PathBuf>);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpaceOfflineMode(pub bool);

#[derive(Component, Reflect, Clone, Copy, Debug, PartialEq, Eq)]
#[reflect(Component)]
#[type_path = "vmux_desktop::layout::side_sheet"]
#[cfg_attr(feature = "store", require(crate::store::Save))]
pub struct SideSheetSectionsExpanded {
    pub projects: bool,
    pub bookmarks: bool,
    pub knowledge: bool,
    pub tools: bool,
}

impl Default for SideSheetSectionsExpanded {
    fn default() -> Self {
        Self {
            projects: false,
            bookmarks: true,
            knowledge: false,
            tools: false,
        }
    }
}

type SpaceRow<'a> = (
    Entity,
    &'a SpaceId,
    &'a EffectiveStartupDir,
    &'a EffectiveStartupUrl,
    &'a SpaceProfile,
);

#[derive(SystemParam)]
pub struct FocusedSpace<'w, 's> {
    startup_pages: Query<'w, 's, &'static PageManifest, With<StartupPage>>,
    focused_window: FocusedWindow<'w, 's>,
    hierarchy: WindowHierarchy<'w, 's>,
    offline_modes: Query<'w, 's, &'static SpaceOfflineMode, With<Space>>,
    spaces: Query<
        'w,
        's,
        (
            Entity,
            &'static SpaceId,
            &'static EffectiveStartupDir,
            &'static EffectiveStartupUrl,
            &'static SpaceProfile,
            Has<CurrentSpace>,
            Has<Active>,
        ),
        With<Space>,
    >,
}

impl FocusedSpace<'_, '_> {
    fn selected(&self) -> Option<SpaceRow<'_>> {
        let focused = self.focused_window.entity().and_then(|focused_window| {
            self.spaces
                .iter()
                .filter(|(entity, _, _, _, _, _, _)| {
                    self.hierarchy.get(*entity) == Some(focused_window)
                })
                .find(|(_, _, _, _, _, current, _)| *current)
                .or_else(|| {
                    self.spaces
                        .iter()
                        .filter(|(entity, _, _, _, _, _, _)| {
                            self.hierarchy.get(*entity) == Some(focused_window)
                        })
                        .find(|(_, _, _, _, _, _, active)| *active)
                })
        });
        focused
            .or_else(|| {
                if self
                    .spaces
                    .iter()
                    .any(|(space, _, _, _, _, _, _)| self.hierarchy.get(space).is_some())
                {
                    return None;
                }
                self.spaces
                    .iter()
                    .find(|(_, _, _, _, _, current, _)| *current)
                    .or_else(|| {
                        self.spaces
                            .iter()
                            .find(|(_, _, _, _, _, _, active)| *active)
                    })
                    .or_else(|| self.spaces.iter().next())
            })
            .map(|(entity, id, startup_dir, startup_url, profile, _, _)| {
                (entity, id, startup_dir, startup_url, profile)
            })
    }

    pub fn get(&self) -> Option<(Entity, Option<PathBuf>)> {
        self.selected()
            .map(|(entity, _, startup_dir, _, _)| (entity, startup_dir.0.clone()))
    }

    pub fn entity(&self) -> Option<Entity> {
        self.selected().map(|(entity, _, _, _, _)| entity)
    }

    pub fn id(&self) -> Option<&str> {
        self.selected().map(|(_, id, _, _, _)| id.0.as_str())
    }

    pub fn profile(&self) -> Option<&str> {
        self.selected()
            .map(|(_, _, _, _, profile)| profile.name.as_str())
    }

    pub fn startup_dir(&self) -> Option<&Path> {
        self.selected()
            .and_then(|(_, _, startup_dir, _, _)| startup_dir.0.as_deref())
    }

    pub fn startup_url(&self) -> Option<&str> {
        self.selected()
            .map(|(_, _, _, startup_url, _)| startup_url.0.as_str())
            .filter(|url| !url.is_empty())
    }

    pub fn resolved_startup_url(&self) -> String {
        ResolvedStartupPageUrl::from((self.startup_pages.single().ok(), self.startup_url())).0
    }

    pub fn offline_only(&self) -> bool {
        self.entity()
            .and_then(|entity| self.offline_modes.get(entity).ok())
            .is_some_and(|mode| mode.0)
    }
}

#[derive(SystemParam)]
pub struct SpaceOfPane<'w, 's> {
    leaf_panes: Query<'w, 's, Entity, (With<Pane>, Without<PaneSplit>)>,
    hierarchy: SpaceHierarchy<'w, 's>,
}

impl SpaceOfPane<'_, '_> {
    pub fn resolve(&self, pane_id: &str) -> Option<Entity> {
        let bits = pane_id.parse::<u64>().ok()?;
        let pane = self.leaf_panes.iter().find(|pane| pane.to_bits() == bits)?;
        self.hierarchy.get(pane)
    }
}

#[derive(SystemParam)]
pub struct SpaceHierarchy<'w, 's> {
    child_of: Query<'w, 's, &'static ChildOf>,
    spaces: Query<'w, 's, (), With<Space>>,
    ids: Query<'w, 's, &'static SpaceId>,
    offline_modes: Query<'w, 's, &'static SpaceOfflineMode>,
}

impl SpaceHierarchy<'_, '_> {
    pub fn get(&self, entity: Entity) -> Option<Entity> {
        let mut current = entity;
        loop {
            if self.spaces.get(current).is_ok() {
                return Some(current);
            }
            match self.child_of.get(current) {
                Ok(parent) => current = parent.parent(),
                Err(_) => return None,
            }
        }
    }

    pub fn id(&self, entity: Entity) -> Option<String> {
        let space = self.get(entity)?;
        self.ids.get(space).ok().map(|id| id.0.clone())
    }

    pub fn offline_only(&self, entity: Entity) -> bool {
        let Some(space) = self.get(entity) else {
            return false;
        };
        self.offline_modes.get(space).is_ok_and(|mode| mode.0)
    }
}

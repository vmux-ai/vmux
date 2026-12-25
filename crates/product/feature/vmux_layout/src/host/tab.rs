use crate::{TabLayoutSpawnContent, TabLayoutSpawnRequest, host::swap::SiblingOrder};
use bevy::ecs::query::QueryFilter;
use bevy::ecs::relationship::Relationship;
use bevy::ecs::system::{Commands, SystemParam};
use bevy::prelude::*;
pub use command::{
    ChooseTreeRequest, CloseRequest, CreateRequest, FindWindowRequest, FocusRequest, MoveRequest,
    OpenRequest, RenameTabRequest, TabCommandPlugin, TabFocus,
};
use input::TabInputPlugin;
use moonshine_save::prelude::*;
use picker::TabPickerPlugin;
pub use picker::{JumpToNodeRequest, RenameTabPromptRequest};
use vmux_ecs::LastActivatedAt;
use vmux_ecs::Order;
use vmux_ecs::launcher::LauncherDismissRequest;
use vmux_ecs::store::StoreAppExt;
pub use vmux_ecs::workspace::TabCommandSet;
use vmux_flex::prelude::*;

use super::{command::LayoutRequestSet, target::SiblingDirection};

mod command;
mod input;
mod picker;
#[cfg(test)]
mod tests;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum TabHandleSet {
    Open,
    CreateFromPage,
    Manage,
}

pub struct TabPlugin;

impl Plugin for TabPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((TabCommandPlugin, TabInputPlugin, TabPickerPlugin))
            .register_stored::<Tab>()
            .register_stored::<TabCustomName>()
            .register_type::<Option<String>>()
            .register_stored::<TabWorkspace>()
            .register_stored::<TabWorktree>()
            .register_stored::<TabDirDecided>()
            .add_message::<CloseTabRequest>()
            .add_message::<vmux_ecs::NewTabRequest>()
            .add_message::<LauncherDismissRequest>()
            .configure_sets(
                Update,
                (
                    TabHandleSet::Open,
                    TabHandleSet::CreateFromPage,
                    TabHandleSet::Manage,
                )
                    .chain()
                    .in_set(LayoutRequestSet::Handle)
                    .in_set(TabCommandSet)
                    .after(vmux_ecs::LayoutSet::EffectiveStartup),
            )
            .add_systems(Update, (open, create).chain().in_set(TabHandleSet::Open))
            .add_systems(
                Update,
                (close, focus, shift, rename, new)
                    .chain()
                    .in_set(TabHandleSet::Manage),
            )
            .add_systems(PostUpdate, (order, track_last_active))
            .add_systems(Update, dismiss_launcher);
    }
}

fn dismiss_launcher(
    opened: Query<
        Entity,
        Or<(
            Added<Tab>,
            Added<crate::pane::Pane>,
            Added<crate::stack::Stack>,
        )>,
    >,
    mut dismiss_launcher: MessageWriter<LauncherDismissRequest>,
) {
    if !opened.is_empty() {
        dismiss_launcher.write(LauncherDismissRequest);
    }
}

#[derive(Message, Clone, Copy)]
pub struct CloseTabRequest {
    pub tab: Entity,
}

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
#[type_path = "vmux_desktop::layout::tab"]
#[require(Save, super::presentation::Layer, super::worktree::CheckoutObservation)]
pub struct Tab {
    pub name: String,
    pub startup_dir: Option<String>,
}

#[derive(QueryFilter)]
pub struct LiveTab {
    _tab: With<Tab>,
    _not_retiring: Without<crate::presentation::Retiring>,
}

impl Tab {
    pub fn bundle() -> impl Bundle {
        (
            Self::default(),
            Transform::default(),
            Visibility::default(),
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                ..default()
            },
        )
    }
}

#[derive(Clone, Copy)]
pub(crate) struct TabSiblings<'a>(pub(crate) &'a [Entity]);

impl TabSiblings<'_> {
    pub(crate) fn next_after_close(self, active: Entity) -> Option<Entity> {
        if self.0.len() <= 1 {
            return None;
        }
        let index = self.0.iter().position(|entity| *entity == active)?;
        let next = if index + 1 < self.0.len() {
            self.0[index + 1]
        } else {
            self.0[index - 1]
        };
        (next != active).then_some(next)
    }
}

#[derive(Component, Reflect, Default, Clone, Debug, PartialEq, Eq)]
#[reflect(Component)]
#[type_path = "vmux_desktop::layout::tab"]
#[require(Save)]
pub struct TabWorkspace {
    pub project_dir: String,
}

#[derive(Component, Reflect, Default, Clone, Debug, PartialEq, Eq)]
#[reflect(Component)]
#[type_path = "vmux_desktop::layout::tab"]
#[require(Save)]
pub struct TabWorktree {
    pub repo_root: String,
    #[reflect(default)]
    pub checkout_dir: String,
    pub branch: String,
    pub base_ref: String,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct TabWorktreeUnavailable {
    pub message: String,
}

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
#[type_path = "vmux_desktop::layout::tab"]
#[require(Save)]
pub struct TabDirDecided;

#[derive(Component, Reflect, Default, Clone, Copy, Debug, PartialEq, Eq)]
#[reflect(Component)]
#[type_path = "vmux_desktop::layout::tab"]
#[require(Save)]
pub struct TabCustomName;

#[derive(SystemParam)]
pub struct TabHierarchy<'w, 's> {
    child_of: Query<'w, 's, &'static ChildOf>,
    children: Query<'w, 's, &'static Children>,
    tabs: Query<'w, 's, &'static Tab, Without<crate::presentation::Retiring>>,
}

impl TabHierarchy<'_, '_> {
    pub fn entity(&self, entity: Entity) -> Option<Entity> {
        let mut current = entity;
        loop {
            if self.tabs.contains(current) {
                return Some(current);
            }
            current = self.child_of.get(current).ok()?.parent();
        }
    }

    pub fn startup_dir(&self, entity: Entity) -> Option<String> {
        let tab = self.entity(entity)?;
        self.tabs.get(tab).ok()?.startup_dir.clone()
    }

    pub fn siblings(&self, active: Entity) -> Vec<Entity> {
        let Ok(child_of) = self.child_of.get(active) else {
            return vec![active];
        };
        let Ok(children) = self.children.get(child_of.get()) else {
            return vec![active];
        };
        children
            .iter()
            .filter(|entity| self.tabs.contains(*entity))
            .collect()
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LastActiveTab {
    pub current: Option<Entity>,
    pub previous: Option<Entity>,
}

#[derive(Event, Clone, Copy, Debug)]
pub struct TabClosed;

fn open(
    mut requests: MessageReader<OpenRequest>,
    tabs: Query<Entity, With<Tab>>,
    focused_window: crate::window::FocusedWindow,
    focused_space: crate::space::FocusedSpace,
    mut layout_requests: MessageWriter<TabLayoutSpawnRequest>,
) {
    for request in requests.read() {
        let Some(window) = focused_window.entity() else {
            continue;
        };
        let Some((space, startup_dir)) = focused_space.get() else {
            continue;
        };
        let requested = request
            .url
            .as_deref()
            .filter(|url| !url.is_empty())
            .or_else(|| focused_space.startup_url());
        let content = match requested {
            Some(url) => TabLayoutSpawnContent::url(url, None),
            None => TabLayoutSpawnContent::startup_url_or_prompt(),
        };
        layout_requests.write(TabLayoutSpawnRequest {
            space,
            primary_window: window,
            name: Some(format!("Tab {}", tabs.iter().count() + 1)),
            startup_dir,
            content,
            clear_pending_stack: true,
            focus: true,
            retire_tab: None,
        });
    }
}

fn create(
    mut requests: MessageReader<CreateRequest>,
    tabs: Query<Entity, With<Tab>>,
    focused_window: crate::window::FocusedWindow,
    focused_space: crate::space::FocusedSpace,
    mut layout_requests: MessageWriter<TabLayoutSpawnRequest>,
) {
    for _ in requests.read() {
        let Some(window) = focused_window.entity() else {
            continue;
        };
        let Some((space, startup_dir)) = focused_space.get() else {
            continue;
        };
        layout_requests.write(TabLayoutSpawnRequest {
            space,
            primary_window: window,
            name: Some(format!("Tab {}", tabs.iter().count() + 1)),
            startup_dir,
            content: TabLayoutSpawnContent::startup_url_or_prompt(),
            clear_pending_stack: true,
            focus: true,
            retire_tab: None,
        });
    }
}

fn close(
    mut requests: MessageReader<CloseRequest>,
    active_tab: crate::stack::ActiveTabParam,
    mut close_requests: MessageWriter<CloseTabRequest>,
) {
    for _ in requests.read() {
        let Some(tab) = active_tab.get() else {
            continue;
        };
        close_requests.write(CloseTabRequest { tab });
    }
}

fn focus(
    mut requests: MessageReader<FocusRequest>,
    active_tab: crate::stack::ActiveTabParam,
    hierarchy: TabHierarchy,
    parents: Query<&ChildOf>,
    last_tabs: Query<&LastActiveTab>,
    activated: Query<&LastActivatedAt>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Some(active) = active_tab.get() else {
            continue;
        };
        let siblings = hierarchy.siblings(active);
        if siblings.is_empty() {
            continue;
        }
        let target = match request.kind {
            TabFocus::Mru => {
                let Ok(parent) = parents.get(active) else {
                    continue;
                };
                let Some(previous) = last_tabs
                    .get(parent.get())
                    .ok()
                    .and_then(|history| history.previous)
                    .filter(|prev| *prev != active && siblings.contains(prev))
                else {
                    continue;
                };
                previous
            }
            TabFocus::Previous | TabFocus::Next => {
                if siblings.len() <= 1 {
                    continue;
                }
                let Some(index) = siblings.iter().position(|entity| *entity == active) else {
                    continue;
                };
                let target_index = if request.kind == TabFocus::Next {
                    (index + 1) % siblings.len()
                } else {
                    (index + siblings.len() - 1) % siblings.len()
                };
                siblings[target_index]
            }
            TabFocus::Index => {
                let Some(index) = request.index.filter(|index| *index < siblings.len()) else {
                    continue;
                };
                siblings[index]
            }
            TabFocus::Last => siblings[siblings.len() - 1],
        };
        if target != active {
            let floor = activated.get(active).map_or(0, |ts| ts.0).saturating_add(1);
            let ts = LastActivatedAt(LastActivatedAt::now().0.max(floor));
            commands.entity(target).insert(ts);
        }
    }
}

fn track_last_active(
    mut spaces: Query<(Entity, Option<&mut LastActiveTab>), With<crate::space::Space>>,
    tabs: Query<(Entity, &ChildOf, Option<&LastActivatedAt>), LiveTab>,
    mut commands: Commands,
) {
    for (space, history) in &mut spaces {
        let active = vmux_ecs::LastActivatedAtOps::latest(
            tabs.iter()
                .filter(|(_, parent, _)| parent.get() == space)
                .map(|(entity, _, activated)| (entity, activated.copied().unwrap_or_default())),
        );
        let Some(active) = active else {
            continue;
        };
        match history {
            Some(mut history) => {
                if history.current != Some(active) {
                    history.previous = history.current;
                    history.current = Some(active);
                }
            }
            None => {
                commands.entity(space).insert(LastActiveTab {
                    current: Some(active),
                    previous: None,
                });
            }
        }
    }
}

fn shift(
    mut requests: MessageReader<MoveRequest>,
    active_tab: crate::stack::ActiveTabParam,
    tabs: Query<Entity, LiveTab>,
    child_of: Query<&ChildOf>,
    mut order: SiblingOrder,
) {
    for request in requests.read() {
        let Some(active) = active_tab.get() else {
            continue;
        };
        let Ok(child_of) = child_of.get(active) else {
            continue;
        };
        let parent = child_of.get();
        let (positions, active_index) = {
            let Ok(children) = order.children.get(parent) else {
                continue;
            };
            let positions = children
                .iter()
                .enumerate()
                .filter(|(_, entity)| tabs.contains(*entity))
                .map(|(index, _)| index)
                .collect::<Vec<_>>();
            let Some(active_index) = SiblingOrder::index(active, children, &positions) else {
                continue;
            };
            (positions, active_index)
        };
        let pair = if request.0 == SiblingDirection::Previous {
            SiblingOrder::previous(active_index)
        } else {
            SiblingOrder::next(active_index, positions.len())
        };
        if let Some((left, right)) = pair {
            order.swap(parent, &positions, left, right);
        }
    }
}

fn rename(
    mut requests: MessageReader<RenameTabRequest>,
    active_tab: crate::stack::ActiveTabParam,
    mut tabs: Query<&mut Tab, Without<crate::presentation::Retiring>>,
    mut prompts: MessageWriter<RenameTabPromptRequest>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let target = request
            .tab
            .as_deref()
            .and_then(|raw| raw.parse::<u64>().ok())
            .and_then(Entity::try_from_bits)
            .filter(|entity| tabs.contains(*entity))
            .or_else(|| active_tab.get());
        let Some(entity) = target else {
            continue;
        };
        let Ok(mut tab) = tabs.get_mut(entity) else {
            continue;
        };
        match request.name.as_deref().map(str::trim) {
            Some(name) if !name.is_empty() => {
                tab.name = name.to_string();
                commands.entity(entity).insert(TabCustomName);
            }
            None => {
                prompts.write(RenameTabPromptRequest {
                    tab: entity,
                    current_name: tab.name.clone(),
                });
            }
            _ => {}
        }
    }
}

fn new(
    mut requests: MessageReader<vmux_ecs::NewTabRequest>,
    tabs: Query<Entity, With<Tab>>,
    focused_window: crate::window::FocusedWindow,
    focused_space: crate::space::FocusedSpace,
    mut layout_requests: MessageWriter<TabLayoutSpawnRequest>,
) {
    for request in requests.read() {
        let Some(window) = focused_window.entity() else {
            continue;
        };
        let Some((space, startup_dir)) = focused_space.get() else {
            continue;
        };
        let name = format!("Tab {}", tabs.iter().count() + 1);
        layout_requests.write(TabLayoutSpawnRequest {
            space,
            primary_window: window,
            name: Some(name),
            startup_dir,
            content: TabLayoutSpawnContent::url(
                request.url.clone(),
                request.pending_prompt.clone(),
            ),
            clear_pending_stack: true,
            focus: true,
            retire_tab: None,
        });
    }
}

fn order(
    spaces: Query<&Children, (With<crate::space::Space>, Changed<Children>)>,
    tab_q: Query<(), LiveTab>,
    mut order_q: Query<&mut Order>,
    mut commands: Commands,
) {
    for children in &spaces {
        let mut idx = 0u32;
        for child in children.iter() {
            if !tab_q.contains(child) {
                continue;
            }
            match order_q.get_mut(child) {
                Ok(mut order) => {
                    if order.0 != idx {
                        order.0 = idx;
                    }
                }
                Err(_) => {
                    commands.entity(child).insert(Order(idx));
                }
            }
            idx += 1;
        }
    }
}

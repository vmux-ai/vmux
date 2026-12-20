use bevy::ecs::relationship::Relationship;
use bevy::ecs::system::Commands;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevy_cef::prelude::HostWindow;
use vmux_ecs::store::{PageRestore, WorkspaceRestoreValidator, WorkspaceStoreValidator};
use vmux_ecs::{CreatedAt, Order, PageMetadata, PageNavigation, PageOpenId, PageOpenTask};
use vmux_flex::prelude::*;

use crate::pane::{Pane, PaneSize, PaneSplit};
use crate::space::Space;
use crate::stack::Stack;
use crate::tab::Tab;
use crate::window::Main;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayoutStoreSet {
    Restore,
}

#[derive(Message, Clone, Copy)]
pub struct LayoutRestoreRequest;

#[derive(Message, Clone, Copy)]
pub struct LayoutRestoreCommitted;

#[derive(Resource, Default)]
struct RestoreState {
    requested: bool,
}

pub(crate) struct LayoutStorePlugin;

impl Plugin for LayoutStorePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreStartup, register)
            .add_message::<LayoutRestoreRequest>()
            .add_message::<LayoutRestoreCommitted>()
            .init_resource::<RestoreState>()
            .add_systems(
                Update,
                (request_restore, restore_views)
                    .chain()
                    .in_set(LayoutStoreSet::Restore),
            );
    }
}

fn register(mut commands: Commands) {
    commands.spawn(WorkspaceRestoreValidator::unique::<crate::space::SpaceId>(
        "Space ID",
    ));
    commands.spawn(WorkspaceRestoreValidator::unique::<crate::pane::PaneId>(
        "Pane ID",
    ));
    commands.spawn(WorkspaceRestoreValidator::ownership::<Space>());
    commands.spawn((
        Name::new("Layout workspace-store validator"),
        WorkspaceStoreValidator {
            name: "empty page metadata",
            rejects: EmptyPageUrlCheck::rejects,
        },
    ));
}

#[derive(Clone, Copy, Default)]
struct EmptyPageUrlCheck {
    has_url: bool,
    has_nonempty_url: bool,
}

impl EmptyPageUrlCheck {
    fn rejects(body: &str) -> bool {
        let mut state = Self::default();
        let mut in_page_metadata = false;
        for line in body.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("\"vmux_header::system::PageMetadata\":") {
                in_page_metadata = true;
                continue;
            }
            if !in_page_metadata {
                continue;
            }
            if let Some(rest) = trimmed.strip_prefix("url: \"")
                && let Some((url, _)) = rest.split_once('"')
            {
                state.has_url = true;
                state.has_nonempty_url |= !url.trim().is_empty();
            }
            if trimmed == ")," {
                in_page_metadata = false;
            }
        }
        state.has_url && !state.has_nonempty_url
    }
}

#[derive(bevy::ecs::system::SystemParam)]
struct PersistedLayout<'w, 's> {
    main: Query<'w, 's, Entity, With<Main>>,
    primary_window: Query<'w, 's, Entity, With<PrimaryWindow>>,
    tabs: Query<
        'w,
        's,
        (Entity, Option<&'static Order>, Option<&'static CreatedAt>),
        (With<Tab>, Without<Node>),
    >,
    spaces: Query<'w, 's, Entity, (With<Space>, Without<Node>)>,
    splits: Query<'w, 's, (Entity, &'static PaneSplit), Without<Node>>,
    panes: Query<'w, 's, Entity, (With<Pane>, Without<PaneSplit>, Without<Node>)>,
    stacks: Query<'w, 's, (Entity, &'static PageMetadata), (With<Stack>, Without<Node>)>,
    pane_sizes: Query<'w, 's, &'static PaneSize>,
    parents: Query<'w, 's, &'static ChildOf>,
    children: Query<'w, 's, &'static Children>,
}

impl PersistedLayout<'_, '_> {
    fn has_pending_views(&self) -> bool {
        !self.tabs.is_empty()
            || !self.spaces.is_empty()
            || !self.splits.is_empty()
            || !self.panes.is_empty()
            || !self.stacks.is_empty()
    }

    fn restored_page_url(url: &str) -> &str {
        if url == crate::ErrorPage::url() {
            return "vmux://start/";
        }
        url
    }

    fn restore_spaces_and_tabs(&self, main: Entity, commands: &mut Commands) {
        for space in &self.spaces {
            commands
                .entity(space)
                .insert((Space::bundle(), ChildOf(main)));
        }

        let mut tabs = self
            .tabs
            .iter()
            .map(|(entity, order, created)| {
                (entity, order.map(|order| order.0), created.map(|v| v.0))
            })
            .collect::<Vec<_>>();
        tabs.sort_by_key(|(_, order, created)| (order.unwrap_or(u32::MAX), created.unwrap_or(0)));
        for (tab, _, _) in tabs {
            commands.entity(tab).insert((
                Transform::default(),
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
            ));
            if let Ok(parent) = self.parents.get(tab) {
                commands.entity(tab).insert(ChildOf(parent.get()));
            }
        }
    }

    fn restore_splits_and_panes(&self, primary_window: Entity, commands: &mut Commands) {
        for (entity, split) in &self.splits {
            let flex_grow = self.pane_sizes.get(entity).map_or(1.0, |s| s.flex_grow);
            let mut node = crate::geometry::PaneSplitOps(split)
                .split_node(flex_grow, crate::event::PANE_GAP_PX);
            node.min_height = Val::Px(0.0);
            commands.entity(entity).insert((
                HostWindow(primary_window),
                Transform::default(),
                node,
            ));
        }

        for pane in &self.panes {
            let flex_grow = self.pane_sizes.get(pane).map_or(1.0, |s| s.flex_grow);
            commands.entity(pane).insert((
                Transform::default(),
                Node {
                    flex_grow,
                    flex_basis: Val::Px(0.0),
                    align_items: AlignItems::Stretch,
                    justify_content: JustifyContent::Stretch,
                    ..default()
                },
            ));
        }
    }

    fn restore_stacks(&self, commands: &mut Commands) -> std::collections::HashSet<Entity> {
        let mut despawned = std::collections::HashSet::new();
        for (stack, metadata) in &self.stacks {
            if metadata.url.is_empty() {
                despawned.insert(stack);
                commands.entity(stack).despawn();
                continue;
            }
            commands.entity(stack).insert((
                Transform::default(),
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(0.0),
                    right: Val::Px(0.0),
                    top: Val::Px(0.0),
                    bottom: Val::Px(0.0),
                    ..default()
                },
            ));
            let id = PageOpenId::new();
            let url = Self::restored_page_url(&metadata.url).to_string();
            if url != metadata.url {
                commands.entity(stack).insert(PageMetadata {
                    title: "Start".to_string(),
                    url: url.clone(),
                    icon: vmux_api::PageIcon::Builtin(vmux_api::BuiltinIcon::Sparkles),
                    bg_color: None,
                });
            }
            commands.entity(stack).insert(PageNavigation::new(id));
            commands.spawn((
                PageOpenTask {
                    id,
                    stack,
                    url,
                    request_id: None,
                },
                PageRestore,
            ));
        }
        despawned
    }

    fn repair_children(
        &self,
        despawned: &std::collections::HashSet<Entity>,
        commands: &mut Commands,
    ) {
        let mut repaired = std::collections::HashSet::new();
        for entity in self
            .splits
            .iter()
            .map(|(entity, _)| entity)
            .chain(self.panes.iter())
            .chain(self.stacks.iter().map(|(entity, _)| entity))
        {
            let Ok(parent) = self.parents.get(entity) else {
                continue;
            };
            let parent = parent.get();
            if !repaired.insert(parent) {
                continue;
            }
            let Ok(children) = self.children.get(parent) else {
                continue;
            };
            for child in children.iter() {
                if despawned.contains(&child) {
                    continue;
                }
                if let Ok(parent) = self.parents.get(child) {
                    commands.entity(child).insert(ChildOf(parent.get()));
                }
            }
        }
    }
}

fn request_restore(
    mut requests: MessageReader<LayoutRestoreRequest>,
    mut state: ResMut<RestoreState>,
) {
    if requests.read().count() > 0 {
        state.requested = true;
    }
}

fn restore_views(
    layout: PersistedLayout,
    mut state: ResMut<RestoreState>,
    mut committed: MessageWriter<LayoutRestoreCommitted>,
    mut commands: Commands,
) {
    if !state.requested {
        return;
    }
    if !layout.has_pending_views() {
        state.requested = false;
        committed.write(LayoutRestoreCommitted);
        return;
    }
    let Ok(main) = layout.main.single() else {
        return;
    };
    let Ok(primary_window) = layout.primary_window.single() else {
        return;
    };

    layout.restore_spaces_and_tabs(main, &mut commands);
    layout.restore_splits_and_panes(primary_window, &mut commands);
    let despawned = layout.restore_stacks(&mut commands);
    layout.repair_children(&despawned, &mut commands);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pane::{PaneSplitDirection, Zoomed};

    #[test]
    fn restored_tabs_are_ordered_before_legacy_tabs() {
        let ordered = Entity::from_bits(1);
        let legacy = Entity::from_bits(2);
        let mut tabs = [(legacy, None, Some(0i64)), (ordered, Some(5u32), Some(999))];
        tabs.sort_by_key(|(_, order, created)| (order.unwrap_or(u32::MAX), created.unwrap_or(0)));

        assert_eq!(tabs.map(|(entity, _, _)| entity), [ordered, legacy]);
    }

    #[test]
    fn empty_page_metadata_rejects_a_persisted_store() {
        assert!(EmptyPageUrlCheck::rejects(
            "\"vmux_header::system::PageMetadata\": (\nurl: \"\",\n),"
        ));
        assert!(!EmptyPageUrlCheck::rejects(
            "\"vmux_header::system::PageMetadata\": (\nurl: \"vmux://start/\",\n),"
        ));
    }

    #[test]
    fn transient_error_page_restores_as_start() {
        assert_eq!(
            PersistedLayout::restored_page_url(crate::ErrorPage::url()),
            "vmux://start/"
        );
        assert_eq!(
            PersistedLayout::restored_page_url("vmux://sessions/"),
            "vmux://sessions/"
        );
    }

    #[test]
    fn restore_splits_and_panes_applies_stored_split_flex_grow() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, LayoutStorePlugin));
        app.world_mut().spawn(Main);
        app.world_mut().spawn(PrimaryWindow);
        let tab = app
            .world_mut()
            .spawn((Tab::default(), Node::default()))
            .id();
        let nested_split = app
            .world_mut()
            .spawn((
                Pane,
                PaneSplit {
                    direction: PaneSplitDirection::Column,
                },
                PaneSize { flex_grow: 3.5 },
                ChildOf(tab),
            ))
            .id();
        let leaf = app
            .world_mut()
            .spawn((Pane, PaneSize { flex_grow: 2.25 }, ChildOf(nested_split)))
            .id();

        app.world_mut().write_message(LayoutRestoreRequest);
        app.update();

        let split_node = app
            .world()
            .get::<Node>(nested_split)
            .expect("split node restored");
        assert_eq!(split_node.flex_grow, 3.5);
        assert_eq!(split_node.align_items, AlignItems::Stretch);
        let leaf_node = app.world().get::<Node>(leaf).expect("leaf node restored");
        assert_eq!(leaf_node.flex_grow, 2.25);
    }

    #[test]
    fn persisted_zoomed_component_restores_hidden_panes_on_startup() {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            LayoutStorePlugin,
            crate::host::zoom::PaneZoomPlugin,
        ));
        app.world_mut().spawn(Main);
        app.world_mut().spawn(PrimaryWindow);
        let tab = app
            .world_mut()
            .spawn((Tab::default(), Node::default()))
            .id();
        let split = app
            .world_mut()
            .spawn((
                Pane,
                PaneSplit {
                    direction: PaneSplitDirection::Row,
                },
                ChildOf(tab),
            ))
            .id();
        let leaf_a = app.world_mut().spawn((Pane, ChildOf(split))).id();
        let leaf_b = app.world_mut().spawn((Pane, ChildOf(split))).id();
        app.world_mut().entity_mut(tab).insert(Zoomed {
            leaf: leaf_a,
            hidden: vec![leaf_b],
        });

        app.world_mut().write_message(LayoutRestoreRequest);
        app.update();
        app.update();

        assert!(app.world().get::<Zoomed>(tab).is_some());
        let hidden_node = app.world().get::<Node>(leaf_b).expect("leaf_b node");
        assert_eq!(hidden_node.display, Display::None);
        assert_eq!(hidden_node.flex_grow, 0.0);
        let visible_node = app.world().get::<Node>(leaf_a).expect("leaf_a node");
        assert_eq!(visible_node.display, Display::Flex);
        let split_node = app.world().get::<Node>(split).expect("split node");
        assert_eq!(split_node.column_gap, Val::Px(0.0));
    }
}

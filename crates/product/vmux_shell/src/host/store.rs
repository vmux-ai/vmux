use std::collections::HashSet;
use std::marker::PhantomData;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::Commands;
use bevy_reflect::prelude::*;
use bevy_transform::prelude::*;
use bevy_window::PrimaryWindow;
use vmux_cef::prelude::HostWindow;
pub use vmux_contract::layout::{LayoutRestoreCommitted, LayoutRestoreRequest};
use vmux_contract::layout::{
    SideSheetSectionsExpanded, SpaceId, SpaceProfile, SynchronizePanes, TabCustomName,
    TabDirDecided, WindowGeometry,
};
use vmux_contract::store::{PageRestore, WorkspaceRestoreValidator};
use vmux_contract::workspace::{TabWorkspace, TabWorktree};
use vmux_contract::{PageNavigation, PageOpenTask};
use vmux_ecs::{CreatedAt, Order, PageMetadata, PageOpenId};
use vmux_flex::prelude::*;
use vmux_store::{Save, StoreValidatorPlugin};

use crate::event::PANE_GAP_PX;
use crate::pane::{LeafPane, PaneSize, PaneSplit, PaneSplitNode};
use crate::space::{Space, SpaceBundle};
use crate::stack::Stack;
use crate::tab::Tab;
use crate::window::Main;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayoutStoreSet {
    Restore,
}

#[derive(Component, Default)]
struct RestoreState {
    requested: bool,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum RestorePhase {
    Request,
    Repair,
    Views,
}

pub(crate) struct LayoutStorePlugin;

impl Plugin for LayoutStorePlugin {
    fn build(&self, app: &mut App) {
        let _ = app.try_register_required_components::<Stack, Save>();
        let _ = app.try_register_required_components::<SynchronizePanes, Save>();
        let _ = app.try_register_required_components::<Tab, Save>();
        let _ = app.try_register_required_components::<TabDirDecided, Save>();
        let _ = app.try_register_required_components::<TabCustomName, Save>();
        let _ = app.try_register_required_components::<SpaceProfile, Save>();
        let _ = app.try_register_required_components::<Space, Save>();
        let _ = app.try_register_required_components::<SpaceId, Save>();
        let _ = app.try_register_required_components::<SideSheetSectionsExpanded, Save>();
        let _ = app.try_register_required_components::<WindowGeometry, Save>();
        let _ = app.try_register_required_components::<TabWorkspace, Save>();
        let _ = app.try_register_required_components::<TabWorktree, Save>();
        app.add_plugins(StoreValidatorPlugin::<EmptyPageUrlCheck>::new(
            "empty page metadata",
            |body| {
                let state = EmptyPageUrlCheck::from(body);
                state.has_url && !state.has_nonempty_url
            },
        ))
        .add_systems(PreStartup, register)
        .add_message::<LayoutRestoreRequest>()
        .add_message::<LayoutRestoreCommitted>()
        .configure_sets(
            Update,
            (
                RestorePhase::Request,
                RestorePhase::Repair,
                RestorePhase::Views,
            )
                .chain()
                .in_set(LayoutStoreSet::Restore),
        )
        .add_systems(
            Update,
            (request_restore, finish_restore)
                .chain()
                .in_set(RestorePhase::Request),
        )
        .add_systems(
            Update,
            repair_restored_children.in_set(RestorePhase::Repair),
        )
        .add_systems(
            Update,
            (
                restore_spaces_and_tabs,
                restore_splits_and_panes,
                restore_stacks,
            )
                .chain()
                .in_set(RestorePhase::Views),
        );
        let world = app.world_mut();
        if world.query::<&RestoreState>().iter(world).next().is_none() {
            world.spawn((Name::new("Layout restore state"), RestoreState::default()));
        }
    }
}

fn register(mut commands: Commands) {
    commands.spawn(WorkspaceRestoreValidator::from((
        PhantomData::<SpaceId>,
        "Space ID",
    )));
    commands.spawn(WorkspaceRestoreValidator::from((
        PhantomData::<crate::pane::PaneId>,
        "Pane ID",
    )));
    commands.spawn(WorkspaceRestoreValidator::from(PhantomData::<Space>));
}

#[derive(Reflect, Clone, Copy, Default)]
struct EmptyPageUrlCheck {
    has_url: bool,
    has_nonempty_url: bool,
}

impl From<&str> for EmptyPageUrlCheck {
    fn from(body: &str) -> Self {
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
        state
    }
}

fn request_restore(
    mut requests: PopulatedMessageReader<LayoutRestoreRequest>,
    mut states: Query<&mut RestoreState>,
) {
    requests.clear();
    if let Ok(mut state) = states.single_mut() {
        state.requested = true;
    }
}

fn finish_restore(
    pending: Query<
        (),
        (
            Or<(
                With<Tab>,
                With<Space>,
                With<PaneSplit>,
                LeafPane,
                With<Stack>,
            )>,
            Without<Node>,
        ),
    >,
    If(mut state): If<Single<&mut RestoreState>>,
    mut committed: MessageWriter<LayoutRestoreCommitted>,
) {
    if state.requested && pending.is_empty() {
        state.requested = false;
        committed.write(LayoutRestoreCommitted);
    }
}

fn repair_restored_children(
    If(state): If<Single<&RestoreState>>,
    main: Query<(), With<Main>>,
    primary_window: Query<(), With<PrimaryWindow>>,
    panes: Query<Entity, (Or<(With<PaneSplit>, LeafPane)>, Without<Node>)>,
    stacks: Query<(Entity, &PageMetadata), (With<Stack>, Without<Node>)>,
    parents: Query<&ChildOf>,
    children: Query<&Children>,
    mut commands: Commands,
) {
    if !state.requested || main.single().is_err() || primary_window.single().is_err() {
        return;
    }
    let despawned: HashSet<Entity> = stacks
        .iter()
        .filter(|(_, metadata)| metadata.url.is_empty())
        .map(|(entity, _)| entity)
        .collect();
    let mut repaired = HashSet::new();
    for entity in panes.iter().chain(stacks.iter().map(|(entity, _)| entity)) {
        let Ok(parent) = parents.get(entity) else {
            continue;
        };
        let parent = parent.get();
        if !repaired.insert(parent) {
            continue;
        }
        let Ok(children) = children.get(parent) else {
            continue;
        };
        for child in children.iter() {
            if despawned.contains(&child) {
                continue;
            }
            if let Ok(parent) = parents.get(child) {
                commands.entity(child).insert(ChildOf(parent.get()));
            }
        }
    }
}

fn restore_spaces_and_tabs(
    If(state): If<Single<&RestoreState>>,
    main: Query<Entity, With<Main>>,
    primary_window: Query<(), With<PrimaryWindow>>,
    spaces: Query<Entity, (With<Space>, Without<Node>)>,
    tabs: Query<(Entity, Option<&Order>, Option<&CreatedAt>), (With<Tab>, Without<Node>)>,
    parents: Query<&ChildOf>,
    mut commands: Commands,
) {
    if !state.requested || primary_window.single().is_err() {
        return;
    }
    let Ok(main) = main.single() else {
        return;
    };
    for space in &spaces {
        commands
            .entity(space)
            .insert((SpaceBundle::default(), ChildOf(main)));
    }
    let mut tabs: Vec<_> = tabs.iter().collect();
    tabs.sort_by_key(|(_, o, c)| (o.map_or(u32::MAX, |v| v.0), c.map_or(0, |v| v.0)));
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
                ..Default::default()
            },
        ));
        if let Ok(parent) = parents.get(tab) {
            commands.entity(tab).insert(ChildOf(parent.get()));
        }
    }
}

fn restore_splits_and_panes(
    If(state): If<Single<&RestoreState>>,
    main: Query<(), With<Main>>,
    primary_window: Query<Entity, With<PrimaryWindow>>,
    splits: Query<(Entity, &PaneSplit), Without<Node>>,
    panes: Query<Entity, (LeafPane, Without<Node>)>,
    pane_sizes: Query<&PaneSize>,
    mut commands: Commands,
) {
    if !state.requested || main.single().is_err() {
        return;
    }
    let Ok(primary_window) = primary_window.single() else {
        return;
    };
    for (entity, split) in &splits {
        let flex_grow = pane_sizes.get(entity).map_or(1.0, |s| s.flex_grow);
        let mut node = PaneSplitNode::from((split.direction, flex_grow, PANE_GAP_PX)).0;
        node.min_height = Val::Px(0.0);
        commands
            .entity(entity)
            .insert((HostWindow(primary_window), Transform::default(), node));
    }
    for pane in &panes {
        let flex_grow = pane_sizes.get(pane).map_or(1.0, |s| s.flex_grow);
        commands.entity(pane).insert((
            Transform::default(),
            Node {
                flex_grow,
                flex_basis: Val::Px(0.0),
                align_items: AlignItems::Stretch,
                justify_content: JustifyContent::Stretch,
                ..Default::default()
            },
        ));
    }
}

fn restore_stacks(
    If(state): If<Single<&RestoreState>>,
    main: Query<(), With<Main>>,
    primary_window: Query<(), With<PrimaryWindow>>,
    stacks: Query<(Entity, &PageMetadata), (With<Stack>, Without<Node>)>,
    mut commands: Commands,
) {
    if !state.requested || main.single().is_err() || primary_window.single().is_err() {
        return;
    }
    for (stack, metadata) in &stacks {
        if metadata.url.is_empty() {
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
                ..Default::default()
            },
        ));
        let id = PageOpenId::new();
        let url = if metadata.url == crate::ErrorPage::url() {
            "vmux://start/".to_string()
        } else {
            metadata.url.clone()
        };
        if url != metadata.url {
            commands.entity(stack).insert(PageMetadata {
                title: "Start".to_string(),
                url: url.clone(),
                icon: vmux_api::PageIcon::Builtin(vmux_api::BuiltinIcon::Sparkles),
                bg_color: None,
            });
        }
        commands.entity(stack).insert(PageNavigation(id));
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::zoom::PaneZoomPlugin;
    use crate::pane::{Pane, PaneSplitDirection, Zoomed};
    use vmux_ecs::time::TimePlugin;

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
        let empty =
            EmptyPageUrlCheck::from("\"vmux_header::system::PageMetadata\": (\nurl: \"\",\n),");
        assert!(empty.has_url && !empty.has_nonempty_url);
        let populated = EmptyPageUrlCheck::from(
            "\"vmux_header::system::PageMetadata\": (\nurl: \"vmux://start/\",\n),",
        );
        assert!(!(populated.has_url && !populated.has_nonempty_url));
    }

    #[test]
    fn transient_error_page_restores_as_start() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            LayoutStorePlugin,
        ));
        app.world_mut().spawn(Main);
        app.world_mut().spawn(PrimaryWindow);
        let error_stack = app
            .world_mut()
            .spawn((
                Stack::default(),
                PageMetadata {
                    title: "Error".to_string(),
                    url: crate::ErrorPage::url().to_string(),
                    icon: vmux_api::PageIcon::default(),
                    bg_color: None,
                },
            ))
            .id();
        let sessions_stack = app
            .world_mut()
            .spawn((
                Stack::default(),
                PageMetadata {
                    title: "Sessions".to_string(),
                    url: "vmux://sessions/".to_string(),
                    icon: vmux_api::PageIcon::default(),
                    bg_color: None,
                },
            ))
            .id();

        app.world_mut().write_message(LayoutRestoreRequest);
        app.update();

        assert_eq!(
            app.world().get::<PageMetadata>(error_stack).unwrap().url,
            "vmux://start/"
        );
        assert_eq!(
            app.world().get::<PageMetadata>(sessions_stack).unwrap().url,
            "vmux://sessions/"
        );
    }

    #[test]
    fn restore_splits_and_panes_applies_stored_split_flex_grow() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            LayoutStorePlugin,
        ));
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
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            TimePlugin,
            LayoutStorePlugin,
            PaneZoomPlugin,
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

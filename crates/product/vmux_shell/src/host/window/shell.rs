use std::collections::HashSet;
use std::path::PathBuf;

use crate::{
    Header, LayoutStartupSet, TabLayoutSpawnContent, TabLayoutSpawnRequest,
    settings::LayoutSettings,
    side_sheet::{SideSheet, SideSheetPosition},
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use bevy_math::prelude::*;
use bevy_transform::prelude::*;
use bevy_window::Window;
use vmux_cef::prelude::*;
use vmux_contract::EffectiveStartupUrl;
use vmux_ecs::LastActivatedAt;
use vmux_ecs::page::PageEmbedSet;
use vmux_ecs::{Active, Order};
use vmux_flex::prelude::*;

use super::{Main, MainColumn, VmuxWindow, WindowFocusSet, WindowShellSet};

pub(super) struct WindowShellPlugin;

impl Plugin for WindowShellPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Startup,
            setup.in_set(LayoutStartupSet::Window).after(PageEmbedSet),
        )
        .add_systems(
            Update,
            (setup, ApplyDeferred)
                .chain()
                .in_set(WindowShellSet)
                .after(WindowFocusSet),
        );
    }
}

#[derive(Component, Clone, Copy, Default)]
pub struct NewWindowWorkspace(Option<Entity>);

impl From<Option<Entity>> for NewWindowWorkspace {
    fn from(space: Option<Entity>) -> Self {
        Self(space)
    }
}

#[cfg(test)]
impl NewWindowWorkspace {
    pub fn from_space(space: Option<Entity>) -> Self {
        Self(space)
    }
}

struct WindowShellFrameSpawn {
    window_entity: Entity,
    root: Entity,
    main_column: Entity,
    side_sheet_width: f32,
    pad_left: f32,
    pad_right: f32,
    pad_top: f32,
    pad_bottom: f32,
}

impl Command for WindowShellFrameSpawn {
    type Out = ();

    fn apply(self, world: &mut World) {
        world.spawn((
            SideSheet,
            SideSheetPosition::Left,
            crate::Open,
            Transform::default(),
            Visibility::Visible,
            Node {
                width: Val::Px(self.side_sheet_width),
                min_height: Val::Px(0.0),
                flex_shrink: 0.0,
                flex_direction: Direction::Column,
                padding: UiRect {
                    top: Val::Px(VmuxWindow::SIDE_SHEET_TOP_PADDING_PX),
                    ..Default::default()
                },
                ..Default::default()
            },
            ChildOf(self.root),
        ));
        world.spawn((
            Header,
            crate::Open,
            Visibility::Visible,
            Transform::default(),
            Node {
                height: Val::Px(crate::event::CEF_RESERVED_HEIGHT_PX),
                flex_shrink: 0.0,
                ..Default::default()
            },
            ChildOf(self.main_column),
        ));
        world.spawn((
            SideSheet,
            SideSheetPosition::Right,
            crate::Open,
            Node {
                width: Val::Px(280.0),
                position_type: PositionType::Absolute,
                right: Val::Px(self.pad_right),
                top: Val::Px(self.pad_top),
                bottom: Val::Px(self.pad_bottom),
                display: Display::None,
                ..Default::default()
            },
            ChildOf(self.root),
        ));
        world.spawn((
            SideSheet,
            SideSheetPosition::Bottom,
            crate::Open,
            Node {
                height: Val::Px(200.0),
                position_type: PositionType::Absolute,
                left: Val::Px(self.pad_left),
                right: Val::Px(self.pad_right),
                bottom: Val::Px(self.pad_bottom),
                display: Display::None,
                ..Default::default()
            },
            ChildOf(self.root),
        ));
        world.spawn((
            crate::cef::LayoutCefBundle::from(self.window_entity),
            ChildOf(self.root),
        ));
    }
}

struct SpawnWindowWorkspace {
    window_entity: Entity,
    main: Entity,
    id: String,
    name: String,
    startup_dir: Option<PathBuf>,
    startup_url: Option<String>,
    expanded_sections: Option<crate::side_sheet::SideSheetSectionsExpanded>,
}

impl Command for SpawnWindowWorkspace {
    type Out = ();

    fn apply(self, world: &mut World) {
        let mut space = world.spawn((
            crate::space::SpaceId(self.id),
            Name::new(self.name),
            Order(0),
            Active,
            crate::space::EffectiveStartupDir(self.startup_dir.clone()),
            EffectiveStartupUrl(self.startup_url.clone().unwrap_or_default()),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            crate::space::SpaceBundle::default(),
            ChildOf(self.main),
        ));
        if let Some(expanded_sections) = self.expanded_sections {
            space.insert(expanded_sections);
        }
        let space = space.id();
        world.write_message(TabLayoutSpawnRequest {
            space,
            primary_window: self.window_entity,
            name: None,
            startup_dir: self.startup_dir,
            content: self
                .startup_url
                .filter(|url| !url.is_empty())
                .map(|url| TabLayoutSpawnContent::from((url, None)))
                .unwrap_or_default(),
            clear_pending_stack: false,
            focus: true,
            retire_tab: None,
        });
        if let Ok(mut window) = world.get_entity_mut(self.window_entity) {
            window.remove::<NewWindowWorkspace>();
        }
    }
}

fn setup(
    windows: Populated<
        (Entity, &Window, Option<&NewWindowWorkspace>),
        Without<vmux_contract::TuiWindow>,
    >,
    roots: Query<&HostWindow, With<VmuxWindow>>,
    spaces: Query<&crate::space::SpaceId, With<crate::space::Space>>,
    source_spaces: Query<
        (
            &crate::space::EffectiveStartupDir,
            &EffectiveStartupUrl,
            Option<&crate::side_sheet::SideSheetSectionsExpanded>,
        ),
        With<crate::space::Space>,
    >,
    If(settings): If<Single<&LayoutSettings>>,
    mut commands: Commands,
) {
    let mut existing_space_ids: HashSet<String> = spaces.iter().map(|id| id.0.clone()).collect();
    let mut next_space_number = existing_space_ids.len() + 1;
    let (pad_right, pad_bottom) = (settings.window.padding, settings.window.padding);
    let side_sheet_width = crate::event::ClampedSideSheetWidth::from(settings.side_sheet.width).0;
    for (window_entity, window, new_workspace) in &windows {
        if roots.iter().any(|root| root.0 == window_entity) {
            continue;
        }
        let m = super::WindowMeters::from(window).0;
        let root = commands
            .spawn((
                VmuxWindow,
                HostWindow(window_entity),
                super::WindowHost(window_entity),
                Viewport(window_entity),
                Transform::from_translation(Vec3::new(0.0, m.y * 0.5, 0.0))
                    .with_scale(Vec3::new(m.x, m.y, 1.0)),
                Node {
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    position_type: PositionType::Relative,
                    flex_direction: Direction::Row,
                    padding: UiRect {
                        right: Val::Px(pad_right),
                        bottom: Val::Px(pad_bottom),
                        ..Default::default()
                    },
                    column_gap: Val::Px(crate::event::SIDE_SHEET_GAP_PX),
                    ..Default::default()
                },
            ))
            .id();
        let main_column = commands
            .spawn((
                MainColumn,
                Transform::default(),
                Node {
                    flex_grow: 1.0,
                    flex_basis: Val::Px(0.0),
                    min_width: Val::Px(0.0),
                    flex_direction: Direction::Column,
                    row_gap: Val::Px(0.0),
                    ..Default::default()
                },
                ChildOf(root),
            ))
            .id();
        let main = commands
            .spawn((
                Main,
                Transform::default(),
                Node {
                    flex_grow: 1.0,
                    min_height: Val::Px(0.0),
                    ..Default::default()
                },
                ChildOf(main_column),
            ))
            .id();
        commands.queue(WindowShellFrameSpawn {
            window_entity,
            root,
            main_column,
            side_sheet_width,
            pad_left: settings.window.padding,
            pad_right,
            pad_top: settings.window.padding,
            pad_bottom,
        });
        if let Some(new_workspace) = new_workspace {
            while existing_space_ids.contains(&format!("space-{next_space_number}")) {
                next_space_number += 1;
            }
            let id = format!("space-{next_space_number}");
            let name = format!("Space {next_space_number}");
            existing_space_ids.insert(id.clone());
            next_space_number += 1;
            let source = new_workspace
                .0
                .and_then(|space| source_spaces.get(space).ok());
            commands.queue(SpawnWindowWorkspace {
                window_entity,
                main,
                id,
                name,
                startup_dir: source.and_then(|(dir, _, _)| dir.0.clone()),
                startup_url: source.map(|(_, url, _)| url.0.clone()),
                expanded_sections: source.and_then(|(_, _, sections)| sections.copied()),
            });
        }
    }
}

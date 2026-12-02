use crate::{
    Header, LayoutStartupSet, TabLayoutSpawnContent, TabLayoutSpawnRequest,
    cef::LayoutCef,
    settings::LayoutSettings,
    side_sheet::{SideSheet, SideSheetPosition},
};
use bevy::ecs::system::Commands;
use bevy::prelude::*;
use bevy::window::Window;
use bevy_cef::prelude::*;
use vmux_ecs::page::PageEmbedSet;
use vmux_ecs::{Active, EffectiveStartupUrl, Order};
use vmux_flex::prelude::*;
use vmux_history::LastActivatedAt;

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

impl NewWindowWorkspace {
    pub fn from_space(space: Option<Entity>) -> Self {
        Self(space)
    }

    fn source(self) -> Option<Entity> {
        self.0
    }
}

fn setup(
    windows: Query<(Entity, &Window, Option<&NewWindowWorkspace>), Without<vmux_ecs::TuiWindow>>,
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
    mut requests: MessageWriter<TabLayoutSpawnRequest>,
    mut commands: Commands,
    settings: Res<LayoutSettings>,
) {
    let mut existing_space_ids: std::collections::HashSet<String> =
        spaces.iter().map(|id| id.0.clone()).collect();
    let mut next_space_number = existing_space_ids.len() + 1;
    for (window_entity, window, new_workspace) in &windows {
        if roots.iter().any(|root| root.0 == window_entity) {
            continue;
        }
        let main = spawn_shell(&mut commands, window_entity, window, &settings);
        if let Some(new_workspace) = new_workspace {
            while existing_space_ids.contains(&format!("space-{next_space_number}")) {
                next_space_number += 1;
            }
            let id = format!("space-{next_space_number}");
            let name = format!("Space {next_space_number}");
            existing_space_ids.insert(id.clone());
            next_space_number += 1;
            let source = new_workspace
                .source()
                .and_then(|space| source_spaces.get(space).ok());
            let startup_dir = source.and_then(|(dir, _, _)| dir.0.clone());
            let startup_url = source.map(|(_, url, _)| url.0.clone());
            let expanded_sections = source.and_then(|(_, _, sections)| sections.copied());
            spawn_workspace(
                &mut commands,
                &mut requests,
                window_entity,
                main,
                id,
                name,
                startup_dir,
                startup_url,
                expanded_sections,
            );
        }
    }
}

fn spawn_shell(
    commands: &mut Commands,
    window_entity: Entity,
    window: &Window,
    settings: &LayoutSettings,
) -> Entity {
    let m = VmuxWindow::meters(window);

    let root_commands = commands.spawn((
        VmuxWindow,
        HostWindow(window_entity),
        FlexViewport(window_entity),
        Transform {
            translation: Vec3::new(0.0, m.y * 0.5, 0.0),
            scale: Vec3::new(m.x, m.y, 1.0),
            ..default()
        },
        Node {
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            position_type: PositionType::Relative,
            flex_direction: FlexDirection::Row,
            padding: UiRect {
                top: Val::Px(0.0),
                left: Val::Px(0.0),
                right: Val::Px(settings.window.pad_right()),
                bottom: Val::Px(settings.window.pad_bottom()),
            },
            column_gap: Val::Px(crate::event::SIDE_SHEET_GAP_PX),
            ..default()
        },
    ));
    let root = root_commands.id();

    let _left_side_sheet = commands
        .spawn((
            SideSheet,
            SideSheetPosition::Left,
            crate::Open,
            Transform::default(),
            Visibility::Visible,
            Node {
                width: Val::Px(
                    crate::event::SideSheetResizeEvent::live(settings.side_sheet.width).clamped(),
                ),
                min_height: Val::Px(0.0),
                flex_shrink: 0.0,
                flex_direction: FlexDirection::Column,
                padding: UiRect {
                    top: Val::Px(VmuxWindow::SIDE_SHEET_TOP_PADDING_PX),
                    ..default()
                },
                ..default()
            },
            ChildOf(root),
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
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(0.0),
                ..default()
            },
            ChildOf(root),
        ))
        .id();

    commands.spawn((
        Header,
        crate::Open,
        Visibility::Visible,
        Transform::default(),
        Node {
            height: Val::Px(crate::event::CEF_RESERVED_HEIGHT_PX),
            flex_shrink: 0.0,
            ..default()
        },
        ChildOf(main_column),
    ));

    let main = commands
        .spawn((
            Main,
            Transform::default(),
            Node {
                flex_grow: 1.0,
                min_height: Val::Px(0.0),
                ..default()
            },
            ChildOf(main_column),
        ))
        .id();

    spawn_side_sheets(commands, root, settings);
    commands.spawn((LayoutCef::bundle(window_entity), ChildOf(root)));
    main
}

fn spawn_side_sheets(commands: &mut Commands, root: Entity, settings: &LayoutSettings) {
    commands.spawn((
        SideSheet,
        SideSheetPosition::Right,
        crate::Open,
        Node {
            width: Val::Px(280.0),
            position_type: PositionType::Absolute,
            right: Val::Px(settings.window.pad_right()),
            top: Val::Px(settings.window.pad_top()),
            bottom: Val::Px(settings.window.pad_bottom()),
            display: Display::None,
            ..default()
        },
        ChildOf(root),
    ));

    commands.spawn((
        SideSheet,
        SideSheetPosition::Bottom,
        crate::Open,
        Node {
            height: Val::Px(200.0),
            position_type: PositionType::Absolute,
            left: Val::Px(settings.window.pad_left()),
            right: Val::Px(settings.window.pad_right()),
            bottom: Val::Px(settings.window.pad_bottom()),
            display: Display::None,
            ..default()
        },
        ChildOf(root),
    ));
}

#[allow(clippy::too_many_arguments)]
fn spawn_workspace(
    commands: &mut Commands,
    requests: &mut MessageWriter<TabLayoutSpawnRequest>,
    window: Entity,
    main: Entity,
    id: String,
    name: String,
    startup_dir: Option<std::path::PathBuf>,
    startup_url: Option<String>,
    expanded_sections: Option<crate::side_sheet::SideSheetSectionsExpanded>,
) {
    let mut space = commands.spawn((
        crate::space::SpaceId(id.clone()),
        Name::new(name),
        Order(0),
        Active,
        crate::space::EffectiveStartupDir(startup_dir.clone()),
        EffectiveStartupUrl(startup_url.clone().unwrap_or_default()),
        LastActivatedAt::now(),
        crate::space::Space::bundle(),
        ChildOf(main),
    ));
    if let Some(expanded_sections) = expanded_sections {
        space.insert(expanded_sections);
    }
    let space = space.id();
    requests.write(TabLayoutSpawnRequest {
        space,
        primary_window: window,
        name: None,
        startup_dir,
        content: startup_url
            .filter(|url| !url.is_empty())
            .map(|url| TabLayoutSpawnContent::url(url, None))
            .unwrap_or_else(TabLayoutSpawnContent::startup_url_or_prompt),
        clear_pending_stack: false,
        focus: true,
    });
    commands.entity(window).remove::<NewWindowWorkspace>();
}

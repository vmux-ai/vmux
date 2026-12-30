use bevy_app::{App, AppExit, First, Last, Plugin, PreUpdate};
use bevy_ecs::prelude::*;
use bevy_math::Vec2;
use vmux_flex::{LayoutContext, PrimaryViewport};

use crate::tui::grid::{Cell, CellGrid, TuiHitMap};
use crate::tui::input::TuiTerminalInput;
use crate::tui::style::ColorProfile;
use crate::tui::terminal::{TerminalDriver, TerminalOptions};
use crate::tui::theme::{TuiPalette, TuiThemeRef};

#[vmux_ecs::system_set]
pub enum TuiInputSet {
    Drain,
    Route,
}

#[vmux_ecs::system_set]
pub struct TuiExitSet;

#[derive(Component, Clone, Copy, Debug, Default)]
pub struct TuiConfig {
    pub headless_size: Option<(u16, u16)>,
    pub options: TerminalOptions,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TuiSession;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TuiViewport {
    pub cols: u16,
    pub rows: u16,
    pub color_profile: ColorProfile,
}

#[derive(Component, Default)]
pub struct TuiAnimationActive(pub bool);

pub struct TerminalSurfacePlugin;

pub type TuiTerminalPlugin = TerminalSurfacePlugin;

impl Plugin for TerminalSurfacePlugin {
    fn build(&self, app: &mut App) {
        let world = app.world_mut();
        if world.query::<&TuiConfig>().iter(world).next().is_none() {
            world.spawn((Name::new("TuiConfig"), TuiConfig::default()));
        }
        if world.query::<&TuiPalette>().iter(world).next().is_none() {
            world.spawn((Name::new("TuiPalette"), TuiPalette::default()));
        }
        if world
            .query::<&TuiAnimationActive>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((
                Name::new("TuiAnimationActive"),
                TuiAnimationActive::default(),
            ));
        }
        app.add_message::<TuiTerminalInput>()
            .configure_sets(PreUpdate, (TuiInputSet::Drain, TuiInputSet::Route).chain())
            .add_systems(First, ensure_session)
            .add_systems(PreUpdate, drain.in_set(TuiInputSet::Drain))
            .add_systems(
                PreUpdate,
                apply_resize
                    .after(TuiInputSet::Drain)
                    .before(TuiInputSet::Route),
            )
            .add_systems(Last, exit_on_interrupt.in_set(TuiExitSet));
    }
}

fn ensure_session(
    sessions: Query<(), With<TuiSession>>,
    configs: Query<&TuiConfig>,
    palettes: Query<&TuiPalette>,
    driver: Option<NonSend<TerminalDriver>>,
    mut commands: Commands,
) {
    if !sessions.is_empty() {
        return;
    }
    let config = configs.iter().next().copied().unwrap_or_default();
    let palette = palettes.iter().next().copied().unwrap_or_default();
    let (cols, rows) = driver
        .as_ref()
        .map(|driver| driver.initial_size)
        .or(config.headless_size)
        .unwrap_or((80, 24));
    let color_profile = driver
        .as_ref()
        .map(|driver| driver.options.color_profile)
        .unwrap_or(config.options.color_profile);
    commands.spawn((
        Name::new("TuiSession"),
        TuiSession,
        PrimaryViewport,
        TuiViewport {
            cols,
            rows,
            color_profile,
        },
        LayoutContext {
            physical_size: Vec2::new(f32::from(cols), f32::from(rows)),
            scale_factor: 1.0,
        },
        CellGrid::from((cols, rows)),
        TuiHitMap::default(),
        TuiThemeRef::from(palette),
    ));
}

fn drain(driver: Option<NonSend<TerminalDriver>>, mut writer: MessageWriter<TuiTerminalInput>) {
    let Some(driver) = driver else {
        return;
    };
    for event in driver.inputs.drain() {
        writer.write(event);
    }
}

fn apply_resize(
    mut inputs: MessageReader<TuiTerminalInput>,
    mut sessions: Query<
        (
            &mut TuiViewport,
            &mut LayoutContext,
            &mut CellGrid,
            &mut TuiHitMap,
        ),
        With<TuiSession>,
    >,
) {
    let mut latest = None;
    for event in inputs.read() {
        if let TuiTerminalInput::Resize { cols, rows } = *event
            && cols > 0
            && rows > 0
        {
            latest = Some((cols, rows));
        }
    }
    let Some((cols, rows)) = latest else {
        return;
    };
    for (mut viewport, mut context, mut grid, mut hits) in &mut sessions {
        viewport.cols = cols;
        viewport.rows = rows;
        context.physical_size = Vec2::new(f32::from(cols), f32::from(rows));
        if grid.cols != cols || grid.rows != rows {
            let len = usize::from(cols) * usize::from(rows);
            grid.cols = cols;
            grid.rows = rows;
            grid.front = vec![Cell::default(); len];
            grid.back = vec![Cell::default(); len];
            grid.committed_cursor = None;
            grid.full_redraw = true;
        }
        hits.regions.clear();
    }
}

fn exit_on_interrupt(
    mut inputs: MessageReader<TuiTerminalInput>,
    mut exits: MessageWriter<AppExit>,
) {
    for event in inputs.read() {
        if matches!(event, TuiTerminalInput::Interrupt) {
            exits.write(AppExit::Success);
            break;
        }
    }
}

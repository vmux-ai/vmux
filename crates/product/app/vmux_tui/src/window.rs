use std::collections::HashMap;
use std::env;
use std::path::PathBuf;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_window::prelude::*;
use bevy_window::{PrimaryWindow, WindowCloseRequested, WindowPosition, WindowResolution};
use vmux_api::protocol::AgentCommandResult;
use vmux_contract::TuiWindow;
use vmux_contract::agent::{
    AgentCommandResponse, AgentRequestMessage, AgentRequestRoutePlugin, AgentRequestRouteSet,
};
use vmux_ecs::input::BypassKeymap;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};

use crate::grid::AnsiApplied;
use crate::platform::{WindowPresentRequest, WindowPresented};
use crate::session::TuiDisplay;
use crate::{AgentTuiWindowOpen, Palette, ThemePreset, TuiWindowHost, TuiWindowHostMut};
use input::{TuiPointerState, TuiWindowInputPlugin};
use raster::{
    BASE_FONT_PT, GridRasterInput, RasterizedGrid, TuiCellMetrics, TuiFramebuffer, TuiGlyphAtlas,
    TuiGridDims,
};

mod font;
mod input;
mod raster;

pub struct TuiWindowPlugin;

struct TuiWindowTick;

impl Plugin for TuiWindowPlugin {
    fn build(&self, app: &mut App) {
        if app
            .world_mut()
            .query::<&TuiGlyphAtlas>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("TuiGlyphAtlas"), TuiGlyphAtlas::default()));
        }
        app.init_non_send::<TuiWindowSessions>()
            .add_message::<OpenTuiWindowRequest>()
            .add_plugins((
                AgentRequestRoutePlugin::<AgentTuiWindowOpen>::default(),
                DeadlinePlugin::<TuiWindowTick>::default(),
                TuiWindowInputPlugin,
            ))
            .add_observer(on_remove)
            .add_systems(
                Update,
                (
                    open_from_agent.after(AgentRequestRouteSet),
                    open_windows,
                    tick,
                    cleanup.run_if(on_message::<WindowCloseRequested>),
                )
                    .chain(),
            );
    }
}

#[derive(Message, Clone, Debug, Default)]
pub struct OpenTuiWindowRequest {
    pub cwd: Option<PathBuf>,
    pub theme: Option<ThemePreset>,
}

#[derive(Default)]
pub(super) struct TuiWindowSessions {
    pub(super) hosts: HashMap<Entity, TuiWindowHost>,
}

fn open_from_agent(
    mut requests: MessageReader<AgentRequestMessage<AgentTuiWindowOpen>>,
    mut open: MessageWriter<OpenTuiWindowRequest>,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    for request in requests.read() {
        let cwd = request.payload.cwd.as_deref().map(PathBuf::from);
        let theme = request
            .payload
            .theme
            .as_deref()
            .and_then(|name| name.parse::<ThemePreset>().ok());
        open.write(OpenTuiWindowRequest { cwd, theme });
        responses.write(request.reply.response(AgentCommandResult::Ok));
    }
}

fn open_windows(
    mut requests: MessageReader<OpenTuiWindowRequest>,
    atlases: Query<&TuiGlyphAtlas>,
    mut sessions: NonSendMut<TuiWindowSessions>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let Ok(atlas) = atlases.single() else {
        return;
    };
    for request in requests.read() {
        let width_logical = 1120u32;
        let height_logical = 720u32;
        let scale = 2.0f32;
        let phys_w = (width_logical as f32 * scale) as u32;
        let phys_h = (height_logical as f32 * scale) as u32;
        let metrics = TuiCellMetrics::from((atlas, scale));
        let TuiGridDims(cols, rows) = TuiGridDims::from((&metrics, phys_w, phys_h));
        let cwd = request
            .cwd
            .clone()
            .or_else(|| env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("/"));
        let host = TuiWindowHost::from((cols, rows, cwd, request.theme));
        let window_entity = commands
            .spawn((
                Window {
                    title: "Vmux TUI".into(),
                    decorations: true,
                    titlebar_shown: true,
                    titlebar_transparent: true,
                    titlebar_show_title: false,
                    titlebar_show_buttons: false,
                    fullsize_content_view: true,
                    resizable: true,
                    visible: true,
                    transparent: false,
                    position: WindowPosition::Automatic,
                    resolution: WindowResolution::new(width_logical, height_logical),
                    ..Default::default()
                },
                TuiWindow,
                BypassKeymap,
                metrics,
                TuiFramebuffer {
                    pixels: Vec::new(),
                    presented_size: (0, 0),
                    needs_present: true,
                },
                TuiPointerState::default(),
                Deadline::<TuiWindowTick>::after(&clock, Duration::from_millis(33)),
            ))
            .id();
        sessions.hosts.insert(window_entity, host);
    }
}

fn tick(
    mut atlases: Query<&mut TuiGlyphAtlas>,
    mut windows: Query<
        (Entity, &Window, &mut TuiCellMetrics, &mut TuiFramebuffer),
        With<TuiWindow>,
    >,
    clock: Res<Clock>,
    mut commands: Commands,
    mut sessions: NonSendMut<TuiWindowSessions>,
) {
    let Ok(mut atlas) = atlases.single_mut() else {
        return;
    };
    let mut exiting = Vec::new();
    for (window_entity, window, mut metrics, mut framebuffer) in &mut windows {
        let Some(host) = sessions.hosts.get_mut(&window_entity) else {
            continue;
        };
        let scale = window.resolution.scale_factor().max(1.0);
        let phys_w = window.resolution.physical_width().max(1);
        let phys_h = window.resolution.physical_height().max(1);
        let target_px = (BASE_FONT_PT * scale.clamp(1.0, 4.0)).round();
        if (metrics.font_size_px - target_px).abs() >= 0.25 {
            *metrics = TuiCellMetrics::from((&*atlas, scale));
        }
        let TuiGridDims(cols, rows) = TuiGridDims::from((&*metrics, phys_w, phys_h));
        let (cols, rows) = (cols.max(20), rows.max(6));
        if (cols, rows) != (host.cols, host.rows) {
            host.cols = cols;
            host.rows = rows;
            let palette = Palette::from(TuiWindowHostMut(host));
            let _ = AnsiApplied::from((&mut host.grid, cols, rows, palette.fg, palette.bg));
            host.last_output.clear();
            let world = host.app.world_mut();
            let mut inner_windows =
                world.query_filtered::<(&mut Window, &mut TuiDisplay), With<PrimaryWindow>>();
            if let Ok((mut inner_win, mut display)) = inner_windows.single_mut(world) {
                display.cols = cols;
                display.rows = rows;
                display.full_clear = true;
                inner_win
                    .resolution
                    .set_physical_resolution(u32::from(cols) * 8, u32::from(rows) * 16);
            }
        }
        let changed = bool::from(TuiWindowHostMut(host));
        let resized = framebuffer.presented_size != (phys_w, phys_h);
        if changed || resized || framebuffer.needs_present {
            let bg = Palette::from(TuiWindowHostMut(host)).bg;
            let _ = RasterizedGrid::from(GridRasterInput {
                atlas: &mut atlas,
                metrics: &metrics,
                grid: &host.grid,
                width: phys_w as usize,
                height: phys_h as usize,
                buf: &mut framebuffer.pixels,
            });
            if WindowPresented::from(WindowPresentRequest {
                entity: window_entity,
                width: phys_w as usize,
                height: phys_h as usize,
                scale: f64::from(scale),
                bg,
                pixels: &mut framebuffer.pixels,
            })
            .0
            {
                framebuffer.presented_size = (phys_w, phys_h);
                framebuffer.needs_present = false;
            }
        }
        let should_exit = {
            let world = host.app.world_mut();
            world
                .query_filtered::<&TuiDisplay, With<PrimaryWindow>>()
                .single(world)
                .ok()
                .and_then(|display| display.exit.as_ref())
                .is_some()
        };
        if should_exit {
            exiting.push(window_entity);
        } else {
            commands
                .entity(window_entity)
                .insert(Deadline::<TuiWindowTick>::after(
                    &clock,
                    Duration::from_millis(33),
                ));
        }
    }
    for entity in exiting {
        sessions.hosts.remove(&entity);
        commands.entity(entity).despawn();
    }
}

fn on_remove(removed: On<Remove<Window>>, mut sessions: NonSendMut<TuiWindowSessions>) {
    sessions.hosts.remove(&removed.event_target());
}

fn cleanup(
    mut close_requests: MessageReader<WindowCloseRequested>,
    mut sessions: NonSendMut<TuiWindowSessions>,
    mut commands: Commands,
) {
    for event in close_requests.read() {
        if sessions.hosts.remove(&event.window).is_some() {
            commands.entity(event.window).despawn();
        }
    }
}

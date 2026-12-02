use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use bevy::prelude::*;
use bevy::window::{WindowCloseRequested, WindowPosition, WindowResolution};
use vmux_api::protocol::AgentCommandResult;
use vmux_ecs::TuiWindow;
use vmux_ecs::agent::{
    AgentCommandResponse, AgentRequestAppExt, AgentRequestMessage, AgentRequestRouteSet,
};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_tui::{AgentTuiWindowOpen, ThemePreset, TuiWindowHost};

use crate::driver::tui_raster::TuiRasterizer;
use crate::tui_window_input::TuiWindowInputPlugin;

pub(crate) struct TuiWindowPlugin;

struct TuiWindowTick;

impl Plugin for TuiWindowPlugin {
    fn build(&self, app: &mut App) {
        app.init_non_send::<TuiWindowSessions>()
            .add_message::<OpenTuiWindowRequest>()
            .add_agent_request::<AgentTuiWindowOpen>()
            .add_plugins((
                DeadlinePlugin::<TuiWindowTick>::default(),
                TuiWindowInputPlugin,
            ))
            .add_systems(
                Update,
                (
                    open_from_agent.after(AgentRequestRouteSet),
                    open_windows,
                    tick,
                    cleanup,
                )
                    .chain(),
            );
    }
}

#[derive(Message, Clone, Debug, Default)]
pub(crate) struct OpenTuiWindowRequest {
    pub cwd: Option<PathBuf>,
    pub theme: Option<ThemePreset>,
}

pub(crate) struct TuiWindowRuntime {
    pub(crate) host: TuiWindowHost,
    pub(crate) raster: TuiRasterizer,
    pub(crate) cursor_cell: (u16, u16),
    pub(crate) left_pressed: bool,
    pub(crate) pixels: Vec<u8>,
    pub(crate) presented_size: (u32, u32),
    pub(crate) needs_present: bool,
}

#[derive(Default)]
pub(crate) struct TuiWindowSessions {
    pub(crate) map: HashMap<Entity, TuiWindowRuntime>,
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
            .and_then(ThemePreset::parse);
        open.write(OpenTuiWindowRequest { cwd, theme });
        responses.write(request.reply.response(AgentCommandResult::Ok));
    }
}

fn open_windows(
    mut requests: MessageReader<OpenTuiWindowRequest>,
    mut sessions: NonSendMut<TuiWindowSessions>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let width_logical = 1120u32;
        let height_logical = 720u32;
        let scale = 2.0f32;
        let phys_w = (width_logical as f32 * scale) as u32;
        let phys_h = (height_logical as f32 * scale) as u32;
        let raster = TuiRasterizer::new(scale);
        let (cols, rows) = raster.grid_dims(phys_w, phys_h);
        let cwd = request
            .cwd
            .clone()
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("/"));
        let host = TuiWindowHost::new(cols, rows, cwd, request.theme);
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
                    ..default()
                },
                TuiWindow,
                Deadline::<TuiWindowTick>::after(&clock, Duration::from_millis(33)),
            ))
            .id();
        sessions.map.insert(
            window_entity,
            TuiWindowRuntime {
                host,
                raster,
                cursor_cell: (1, 1),
                left_pressed: false,
                pixels: Vec::new(),
                presented_size: (0, 0),
                needs_present: true,
            },
        );
    }
}

fn tick(
    mut sessions: NonSendMut<TuiWindowSessions>,
    windows: Query<(Entity, &Window), With<TuiWindow>>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let mut exiting = Vec::new();
    for (window_entity, window) in &windows {
        let Some(runtime) = sessions.map.get_mut(&window_entity) else {
            continue;
        };
        let scale = window.resolution.scale_factor().max(1.0);
        let phys_w = window.resolution.physical_width().max(1);
        let phys_h = window.resolution.physical_height().max(1);
        runtime.raster.set_scale(scale);
        let (cols, rows) = runtime.raster.grid_dims(phys_w, phys_h);
        runtime.host.resize(cols, rows);
        let changed = runtime.host.step();
        let resized = runtime.presented_size != (phys_w, phys_h);
        if changed || resized || runtime.needs_present {
            let bg = runtime.host.background();
            runtime.raster.render_into(
                runtime.host.grid(),
                phys_w as usize,
                phys_h as usize,
                &mut runtime.pixels,
            );
            if TuiRasterizer::present_to_window(
                window_entity,
                phys_w as usize,
                phys_h as usize,
                f64::from(scale),
                bg,
                &mut runtime.pixels,
            ) {
                runtime.presented_size = (phys_w, phys_h);
                runtime.needs_present = false;
            }
        }
        if runtime.host.should_exit() {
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
        sessions.map.remove(&entity);
        commands.entity(entity).despawn();
    }
}

fn cleanup(
    mut close_requests: MessageReader<WindowCloseRequested>,
    mut removed: RemovedComponents<Window>,
    mut sessions: NonSendMut<TuiWindowSessions>,
    mut commands: Commands,
) {
    for event in close_requests.read() {
        if sessions.map.remove(&event.window).is_some() {
            commands.entity(event.window).despawn();
        }
    }
    for entity in removed.read() {
        sessions.map.remove(&entity);
    }
}

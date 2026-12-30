use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_window::PrimaryWindow;
use bevy_window::prelude::*;
use vmux_flex::Node;
use vmux_layout::PaneSize;
use vmux_layout::pane::Pane;
use vmux_layout::settings::LayoutSettings;
use vmux_setting::{ResolvedColorScheme, ResolvedScheme};
use vmux_terminal::{TerminalSettings, TerminalTheme};

use crate::input::TuiCopyModeState;
use crate::platform::{TerminalChunkPolled, TerminalDimensions};
use crate::render::{FramePass, HitMap, RenderedFrame, TuiRenderPlugin};
use crate::terminal::TerminalDriver;
use crate::theme::{BarPosition, ThemePreset};
use crate::tty_session::{TerminalColorProfile, TtySessionProfile};
#[cfg(test)]
use crate::world::{LayoutProjection, Rect, SplitAxis};

pub(crate) use input::SessionInputSet;
use input::TuiSessionInputPlugin;
use sync::TuiSessionSyncPlugin;
use types::TuiPendingKey;
pub(crate) use types::{
    CommandPromptHistory, CommandPromptModal, FindWindowModal, PaneDragTarget, PaneResizeDrag,
    PaneWeightResize, PasteBufferPickerModal, RenameTabModal, SidebarResizeDrag, SpacePickerModal,
    SpacePickerMode, TreePickerModal, TuiDisplay, TuiInputQueue, TuiModals, TuiPasteBuffers,
    TuiTextSelectAnchor, TuiTextSelectDrag,
};

mod input;
mod modal_input;
mod sync;
#[cfg(test)]
mod tests;
mod types;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum SessionSet {
    Poll,
    Input,
    Resize,
}

pub(crate) struct TuiSessionPlugin {
    pub(crate) cols: u16,
    pub(crate) rows: u16,
    pub(crate) bar_position: BarPosition,
    pub(crate) sidebar_width: Option<u16>,
    pub(crate) theme: ThemePreset,
    pub(crate) explicit_theme: bool,
    pub(crate) color: bool,
}

impl Plugin for TuiSessionPlugin {
    fn build(&self, app: &mut App) {
        let seed = (
            self.cols,
            self.rows,
            self.bar_position,
            self.sidebar_width,
            self.theme,
            self.explicit_theme,
            self.color,
        );
        let world = app.world_mut();
        if world
            .query::<&CommandPromptHistory>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((
                Name::new("CommandPromptHistory"),
                CommandPromptHistory::default(),
            ));
        }
        if world
            .query::<&TuiPasteBuffers>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((Name::new("TuiPasteBuffers"), TuiPasteBuffers::default()));
        }
        app.add_plugins((TuiRenderPlugin, TuiSessionInputPlugin, TuiSessionSyncPlugin))
            .add_message::<PaneWeightResize>()
            .configure_sets(
                PreUpdate,
                (SessionSet::Poll, SessionSet::Input, SessionSet::Resize)
                    .chain()
                    .before(bevy_input::InputSystems),
            )
            .add_systems(
                Startup,
                (
                    move |windows: Query<Entity, With<PrimaryWindow>>, mut commands: Commands| {
                        for window in &windows {
                            commands.entity(window).insert((
                                TuiDisplay {
                                    cols: seed.0,
                                    rows: seed.1,
                                    bar_position: seed.2,
                                    sidebar_width: seed.3,
                                    theme: seed.4,
                                    explicit_theme: seed.5,
                                    focus_follows_mouse: false,
                                    color: seed.6,
                                    full_clear: true,
                                    modal_closed: false,
                                    last_render: Instant::now() - Duration::from_secs(1),
                                    seen_pane: false,
                                    exit: None,
                                },
                                HitMap::default(),
                                FramePass::default(),
                                RenderedFrame::default(),
                                SidebarResizeDrag::default(),
                                PaneResizeDrag::default(),
                                TuiTextSelectDrag::default(),
                                TuiCopyModeState::default(),
                                TuiInputQueue::default(),
                                TuiPendingKey::default(),
                            ));
                        }
                    },
                    init_display,
                )
                    .chain()
                    .after(vmux_layout::LayoutStartupSet::DefaultTab),
            )
            .add_systems(
                PreUpdate,
                (
                    (sync_terminal_size, poll_terminal)
                        .chain()
                        .in_set(SessionSet::Poll),
                    apply_pane_resize.in_set(SessionSet::Resize),
                ),
            );
    }
}

fn init_display(
    layout: Query<&LayoutSettings>,
    terminal: Query<&TerminalSettings>,
    profiles: Query<&TtySessionProfile>,
    schemes: Query<&ResolvedColorScheme>,
    mut windows: Query<&mut TuiDisplay, With<PrimaryWindow>>,
) {
    let Ok(layout) = layout.single() else {
        return;
    };
    let Ok(terminal) = terminal.single() else {
        return;
    };
    let is_light = schemes
        .iter()
        .next()
        .is_some_and(|scheme| scheme.0 == ResolvedScheme::Light);
    let monochrome = profiles
        .iter()
        .next()
        .is_some_and(|session| session.color_profile == TerminalColorProfile::Monochrome);
    for mut display in &mut windows {
        display.focus_follows_mouse = layout.pane.focus_follows_mouse;
        if monochrome {
            display.color = false;
        }
        if !display.explicit_theme {
            let resolved = TerminalTheme::resolve_from(terminal, &terminal.default_theme);
            let base = resolved
                .color_scheme
                .parse::<ThemePreset>()
                .unwrap_or(display.theme);
            display.theme = ThemePreset::from((base, is_light));
        }
    }
}

fn sync_terminal_size(
    drivers: Query<&TerminalDriver>,
    mut windows: Query<(&mut Window, &mut TuiDisplay), With<PrimaryWindow>>,
) {
    if drivers.is_empty() {
        return;
    }
    let (new_cols, new_rows) = TerminalDimensions::from(()).0;
    for (mut window, mut display) in &mut windows {
        if (new_cols, new_rows) != (display.cols, display.rows) {
            display.cols = new_cols;
            display.rows = new_rows;
            display.full_clear = true;
            window
                .resolution
                .set_physical_resolution(u32::from(new_cols) * 8, u32::from(new_rows) * 16);
        }
    }
}

fn poll_terminal(
    mut drivers: Query<&mut TerminalDriver>,
    mut windows: Query<(&mut TuiDisplay, &mut TuiInputQueue, &TuiPendingKey), With<PrimaryWindow>>,
) {
    let Ok(mut driver) = drivers.single_mut() else {
        return;
    };
    let Ok((mut display, mut queue, pending)) = windows.single_mut() else {
        return;
    };
    if pending.0.is_some() || !queue.chunks.is_empty() || queue.active.is_some() {
        return;
    }
    let timeout_ms = if display.full_clear {
        0
    } else if !display.seen_pane {
        2
    } else {
        16
    };
    let Some((bytes, flush)) = TerminalChunkPolled::from((&mut driver.pending_input, timeout_ms)).0
    else {
        display.exit = Some(Ok(()));
        return;
    };
    if !bytes.is_empty() {
        queue.chunks.push_back((bytes, flush));
    }
}

fn apply_pane_resize(
    mut resizes: MessageReader<PaneWeightResize>,
    mut nodes: Query<&mut Node, With<Pane>>,
    mut sizes: Query<&mut PaneSize, With<Pane>>,
) {
    for resize in resizes.read() {
        if let Ok(mut node) = nodes.get_mut(resize.previous) {
            node.flex_grow = resize.previous_grow;
        }
        if let Ok(mut node) = nodes.get_mut(resize.next) {
            node.flex_grow = resize.next_grow;
        }
        if let Ok(mut size) = sizes.get_mut(resize.previous) {
            size.flex_grow = resize.previous_grow;
        }
        if let Ok(mut size) = sizes.get_mut(resize.next) {
            size.flex_grow = resize.next_grow;
        }
    }
}

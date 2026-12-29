use std::time::Duration;

use super::Header;
use crate::Open;
use crate::event::CEF_RESERVED_HEIGHT_PX;
use crate::settings::LayoutSettings;
use crate::side_sheet::{SideSheet, SideSheetPosition};
use crate::window::VmuxWindow;
use bevy_app::prelude::*;
use bevy_ecs::prelude::Commands;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_time::prelude::*;
use bevy_window::prelude::Window;
use vmux_cef::prelude::HostWindow;
pub use vmux_contract::layout::LayoutHidden;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_feature::command::CommandMessagePlugin;
#[cfg(test)]
use vmux_feature::manifest::FeaturePlugin;
use vmux_flex::prelude::*;
use vmux_ui::motion::Motion;

use super::command::LayoutRequestSet;

pub struct TogglePlugin;

struct LayoutAnimation;

impl Plugin for TogglePlugin {
    fn build(&self, app: &mut App) {
        #[cfg(test)]
        app.add_plugins(FeaturePlugin::new(crate::Feature::MANIFEST));
        app.add_plugins((
            DeadlinePlugin::<LayoutAnimation>::default(),
            crate::zen_peek::ZenPeekPlugin,
            CommandMessagePlugin {
                registrations: &[
                    ToggleLayoutRequest::COMMAND_MESSAGE,
                    ToggleUrlBarRequest::COMMAND_MESSAGE,
                ],
            },
        ))
        .add_message::<ToggleLayoutRequest>()
        .add_message::<ToggleUrlBarRequest>()
        .add_message::<StartVisibilityTransition>()
        .add_systems(
            Update,
            (
                (update_visibility, start_visibility_transition)
                    .chain()
                    .in_set(LayoutRequestSet::Handle),
                animate,
            )
                .chain(),
        )
        .add_systems(
            PostUpdate,
            sync_window_padding.before(LayoutSystems::Layout),
        );
    }
}

#[vmux_feature::command::command("toggle_layout")]
#[derive(Message)]
struct ToggleLayoutRequest;

#[vmux_feature::command::command("toggle_url_bar")]
#[derive(Message)]
struct ToggleUrlBarRequest;

#[derive(Component, Default, Debug)]
#[component(storage = "SparseSet")]
pub struct UrlBarHidden;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct LayoutTransition {
    hide: bool,
    elapsed: f32,
    started: Duration,
    header_start: f32,
    side_sheet_start: f32,
    pad_top_start: f32,
    pad_left_start: f32,
    gap_start: f32,
    header_end: f32,
    side_sheet_end: f32,
    pad_top_end: f32,
    pad_left_end: f32,
    gap_end: f32,
}

impl LayoutTransition {
    const DURATION: f32 = Motion::LAYOUT_MS as f32 / 1000.0;
}

impl
    From<(
        &StartVisibilityTransition,
        Duration,
        f32,
        f32,
        (f32, f32, f32),
        Option<&Self>,
        &LayoutSettings,
    )> for LayoutTransition
{
    fn from(
        (
            request,
            started,
            header_start,
            side_sheet_start,
            (pad_top_start, pad_left_start, gap_start),
            previous,
            settings,
        ): (
            &StartVisibilityTransition,
            Duration,
            f32,
            f32,
            (f32, f32, f32),
            Option<&Self>,
            &LayoutSettings,
        ),
    ) -> Self {
        let StartVisibilityTransition {
            url_only,
            hide,
            hide_url,
            ..
        } = *request;
        let side_sheet_open_width =
            crate::event::ClampedSideSheetWidth::from(settings.side_sheet.width).0;
        Self {
            hide: if url_only {
                previous.is_some_and(|transition| transition.hide)
            } else {
                hide
            },
            elapsed: 0.0,
            started,
            header_start,
            side_sheet_start,
            pad_top_start,
            pad_left_start,
            gap_start,
            header_end: if hide && (!url_only || hide_url) {
                0.0
            } else if hide_url {
                36.0
            } else {
                CEF_RESERVED_HEIGHT_PX
            },
            side_sheet_end: if url_only {
                previous
                    .map(|transition| transition.side_sheet_end)
                    .unwrap_or(side_sheet_start)
            } else if hide {
                0.0
            } else {
                side_sheet_open_width
            },
            pad_top_end: if url_only {
                previous
                    .map(|transition| transition.pad_top_end)
                    .unwrap_or(pad_top_start)
            } else if hide {
                settings.window.padding
            } else {
                0.0
            },
            pad_left_end: if url_only {
                previous
                    .map(|transition| transition.pad_left_end)
                    .unwrap_or(pad_left_start)
            } else if hide {
                settings.window.padding
            } else {
                0.0
            },
            gap_end: if url_only {
                previous
                    .map(|transition| transition.gap_end)
                    .unwrap_or(gap_start)
            } else if hide {
                0.0
            } else {
                crate::event::SIDE_SHEET_GAP_PX
            },
        }
    }
}

fn sync_window_padding(
    If(settings): If<Single<&LayoutSettings>>,
    hidden_windows: Query<(), With<LayoutHidden>>,
    transitions: Query<(), With<LayoutTransition>>,
    mut window_q: Populated<(&HostWindow, &mut Node), With<VmuxWindow>>,
) {
    for (host, mut node) in &mut window_q {
        if transitions.contains(host.0) {
            continue;
        }
        let (top, left) = if hidden_windows.contains(host.0) {
            (settings.window.padding, settings.window.padding)
        } else {
            (0.0, 0.0)
        };
        let want_top = Val::Px(top);
        let want_left = Val::Px(left);
        if node.padding.top != want_top || node.padding.left != want_left {
            node.padding.top = want_top;
            node.padding.left = want_left;
        }
    }
}

#[derive(Message, Clone, Copy)]
struct StartVisibilityTransition {
    window: Entity,
    url_only: bool,
    hide: bool,
    hide_url: bool,
}

#[derive(SystemParam)]
struct WindowBars<'w, 's> {
    headers: Query<'w, 's, (Entity, &'static Node), With<Header>>,
    side_sheets:
        Query<'w, 's, (Entity, &'static SideSheetPosition, &'static Node), With<SideSheet>>,
    roots: Query<'w, 's, (&'static HostWindow, &'static Node), With<VmuxWindow>>,
    hierarchy: crate::window::WindowHierarchy<'w, 's>,
}

impl WindowBars<'_, '_> {
    fn header_height(&self, window: Entity, fallback: f32) -> f32 {
        self.headers
            .iter()
            .find(|(entity, _)| self.hierarchy.get(*entity) == Some(window))
            .and_then(|(_, node)| match node.height {
                Val::Px(height) => Some(height),
                _ => None,
            })
            .unwrap_or(fallback)
    }

    fn left_side_sheet_width(&self, window: Entity) -> f32 {
        self.side_sheets
            .iter()
            .find(|(entity, position, _)| {
                **position == SideSheetPosition::Left && self.hierarchy.get(*entity) == Some(window)
            })
            .and_then(|(_, _, node)| match node.width {
                Val::Px(width) => Some(width),
                _ => None,
            })
            .unwrap_or_default()
    }

    fn root_insets(&self, window: Entity) -> (f32, f32, f32) {
        self.roots
            .iter()
            .find(|(host, _)| host.0 == window)
            .map(|(_, node)| {
                let top = match node.padding.top {
                    Val::Px(value) => value,
                    _ => 0.0,
                };
                let left = match node.padding.left {
                    Val::Px(value) => value,
                    _ => 0.0,
                };
                let gap = match node.column_gap {
                    Val::Px(value) => value,
                    _ => 0.0,
                };
                (top, left, gap)
            })
            .unwrap_or_default()
    }

    fn open_headers(&self, window: Entity, commands: &mut Commands) {
        for (entity, _) in &self.headers {
            if self.hierarchy.get(entity) == Some(window) {
                commands.entity(entity).insert(Open);
            }
        }
    }

    fn open_left_side_sheets(&self, window: Entity, commands: &mut Commands) {
        for (entity, position, _) in &self.side_sheets {
            if *position == SideSheetPosition::Left && self.hierarchy.get(entity) == Some(window) {
                commands.entity(entity).insert(Open);
            }
        }
    }
}

fn update_visibility(
    mut reader: MessageReader<ToggleLayoutRequest>,
    mut url_reader: MessageReader<ToggleUrlBarRequest>,
    focused_window: crate::window::FocusedWindow,
    windows: Query<(Has<LayoutHidden>, Has<UrlBarHidden>)>,
    mut transitions: MessageWriter<StartVisibilityTransition>,
    mut commands: Commands,
) {
    for url_only in reader
        .read()
        .map(|_| false)
        .chain(url_reader.read().map(|_| true))
    {
        let Some(window) = focused_window.entity() else {
            continue;
        };
        let (layout_hidden, url_hidden) = windows.get(window).unwrap_or((false, false));
        let hide = if url_only {
            layout_hidden
        } else {
            !layout_hidden
        };
        let hide_url = if url_only { !url_hidden } else { hide };
        if !url_only {
            if hide {
                commands.entity(window).insert(LayoutHidden);
            } else {
                commands.entity(window).remove::<LayoutHidden>();
            }
        }
        if hide_url {
            commands.entity(window).insert(UrlBarHidden);
        } else {
            commands.entity(window).remove::<UrlBarHidden>();
        }
        transitions.write(StartVisibilityTransition {
            window,
            url_only,
            hide,
            hide_url,
        });
    }
}

fn start_visibility_transition(
    mut requests: PopulatedMessageReader<StartVisibilityTransition>,
    existing: Query<&LayoutTransition>,
    If(settings): If<Single<&LayoutSettings>>,
    time: Res<Time>,
    bars: WindowBars,
    mut commands: Commands,
) {
    for request in requests.read() {
        let header_fallback = if request.hide {
            CEF_RESERVED_HEIGHT_PX
        } else {
            0.0
        };
        let header_start = bars.header_height(request.window, header_fallback);
        let side_sheet_start = bars.left_side_sheet_width(request.window);
        let insets = bars.root_insets(request.window);
        let previous = request
            .url_only
            .then(|| existing.get(request.window).ok())
            .flatten();
        let transition = LayoutTransition::from((
            request,
            time.elapsed(),
            header_start,
            side_sheet_start,
            insets,
            previous,
            *settings,
        ));
        let open_header = transition.header_end > 0.0;
        commands.entity(request.window).insert(transition);
        if open_header {
            bars.open_headers(request.window, &mut commands);
        }
        if !request.url_only && !request.hide {
            bars.open_left_side_sheets(request.window, &mut commands);
        }
    }
}

fn animate(
    time: Res<Time>,
    clock: Res<Clock>,
    mut transitions: Populated<(Entity, &mut LayoutTransition), With<Window>>,
    mut layout: ParamSet<(
        Query<(Entity, &mut Node), With<Header>>,
        Query<(Entity, &SideSheetPosition, &mut Node), With<SideSheet>>,
        Query<(&HostWindow, &mut Node), With<VmuxWindow>>,
    )>,
    hierarchy: crate::window::WindowHierarchy,
    mut commands: Commands,
) {
    for (window, mut transition) in &mut transitions {
        let elapsed = time
            .elapsed()
            .saturating_sub(transition.started)
            .as_secs_f32()
            .min(LayoutTransition::DURATION);
        transition.elapsed = elapsed;
        let progress = 1.0 - (1.0 - elapsed / LayoutTransition::DURATION).powi(3);
        let header_end = transition.header_end;
        let side_sheet_end = transition.side_sheet_end;
        let pad_top_end = transition.pad_top_end;
        let pad_left_end = transition.pad_left_end;
        {
            let mut headers = layout.p0();
            for (entity, mut node) in &mut headers {
                if hierarchy.get(entity) == Some(window) {
                    node.height = Val::Px(
                        transition.header_start + (header_end - transition.header_start) * progress,
                    );
                }
            }
        }
        {
            let mut side_sheets = layout.p1();
            for (entity, position, mut node) in &mut side_sheets {
                if *position == SideSheetPosition::Left && hierarchy.get(entity) == Some(window) {
                    node.width = Val::Px(
                        transition.side_sheet_start
                            + (side_sheet_end - transition.side_sheet_start) * progress,
                    );
                }
            }
        }
        {
            let mut roots = layout.p2();
            for (host, mut node) in &mut roots {
                if host.0 == window {
                    node.column_gap = Val::Px(
                        transition.gap_start
                            + (transition.gap_end - transition.gap_start) * progress,
                    );
                    node.padding.top = Val::Px(
                        transition.pad_top_start
                            + (pad_top_end - transition.pad_top_start) * progress,
                    );
                    node.padding.left = Val::Px(
                        transition.pad_left_start
                            + (pad_left_end - transition.pad_left_start) * progress,
                    );
                }
            }
        }
        if elapsed >= LayoutTransition::DURATION {
            if header_end <= 0.0 {
                let mut headers = layout.p0();
                for (entity, _) in &mut headers {
                    if hierarchy.get(entity) == Some(window) {
                        commands.entity(entity).remove::<Open>();
                    }
                }
            }
            if transition.hide && side_sheet_end <= 0.0 {
                let mut side_sheets = layout.p1();
                for (entity, position, _) in &mut side_sheets {
                    if *position == SideSheetPosition::Left && hierarchy.get(entity) == Some(window)
                    {
                        commands.entity(entity).remove::<Open>();
                    }
                }
            }
            commands
                .entity(window)
                .remove::<(LayoutTransition, Deadline<LayoutAnimation>)>();
        } else {
            commands
                .entity(window)
                .insert(Deadline::<LayoutAnimation>::after(
                    &clock,
                    Duration::from_millis(16),
                ));
        }
    }
}

#[cfg(test)]
impl LayoutTransition {
    pub(super) fn finished() -> Self {
        Self {
            hide: false,
            elapsed: Self::DURATION,
            started: Duration::ZERO,
            header_start: 0.0,
            side_sheet_start: 0.0,
            pad_top_start: 0.0,
            pad_left_start: 0.0,
            gap_start: 0.0,
            header_end: CEF_RESERVED_HEIGHT_PX,
            side_sheet_end: 0.0,
            pad_top_end: 0.0,
            pad_left_end: 0.0,
            gap_end: 0.0,
        }
    }
}

#[cfg(test)]
mod tests;

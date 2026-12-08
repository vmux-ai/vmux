use super::Header;
use crate::Open;
use crate::event::CEF_RESERVED_HEIGHT_PX;
use crate::settings::LayoutSettings;
use crate::side_sheet::{SideSheet, SideSheetPosition};
use crate::window::VmuxWindow;
use bevy::prelude::*;
use bevy::prelude::{Commands, Window};
use bevy_cef::prelude::HostWindow;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
#[cfg(test)]
use vmux_feature::manifest::FeaturePlugin;
use vmux_flex::prelude::*;

use super::command::LayoutRequestSet;

pub struct TogglePlugin;

struct LayoutAnimation;

impl Plugin for TogglePlugin {
    fn build(&self, app: &mut App) {
        #[cfg(test)]
        app.add_plugins(FeaturePlugin::<crate::Feature>::default());
        if !app.is_plugin_added::<vmux_command::CommandRuntimePlugin>() {
            app.add_plugins(vmux_command::CommandRuntimePlugin);
        }
        app.add_plugins((
            DeadlinePlugin::<LayoutAnimation>::default(),
            crate::zen_peek::ZenPeekPlugin,
        ))
        .add_message::<ToggleLayoutRequest>()
        .add_message::<ToggleUrlBarRequest>()
        .add_systems(
            Update,
            (
                handle_visibility_requests.in_set(LayoutRequestSet::Handle),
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

#[vmux_command::command(message)]
#[derive(Message)]
struct ToggleLayoutRequest;

impl TryFrom<&vmux_command::CommandInvocation> for ToggleLayoutRequest {
    type Error = ();

    fn try_from(invocation: &vmux_command::CommandInvocation) -> Result<Self, Self::Error> {
        (invocation.id == "toggle_layout").then_some(Self).ok_or(())
    }
}

#[vmux_command::command(message)]
#[derive(Message)]
struct ToggleUrlBarRequest;

impl TryFrom<&vmux_command::CommandInvocation> for ToggleUrlBarRequest {
    type Error = ();

    fn try_from(invocation: &vmux_command::CommandInvocation) -> Result<Self, Self::Error> {
        (invocation.id == "toggle_url_bar")
            .then_some(Self)
            .ok_or(())
    }
}

#[derive(Component, Default, Debug)]
pub struct UrlBarHidden;

#[derive(Component, Default, Debug)]
pub struct LayoutHidden;

#[derive(Component)]
pub(super) struct LayoutTransition {
    hide: bool,
    elapsed: f32,
    started: std::time::Duration,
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

struct LayoutTransitionMut<'a>(&'a mut LayoutTransition);

impl LayoutTransitionMut<'_> {
    fn progress(&mut self, now: std::time::Duration) -> f32 {
        self.0.elapsed = now
            .saturating_sub(self.0.started)
            .as_secs_f32()
            .min(LayoutTransition::DURATION);
        let linear = self.0.elapsed / LayoutTransition::DURATION;
        1.0 - (1.0 - linear).powi(3)
    }

    fn complete(&self) -> bool {
        self.0.elapsed >= LayoutTransition::DURATION
    }

    fn value(start: f32, end: f32, progress: f32) -> f32 {
        start + (end - start) * progress
    }
}

impl LayoutTransition {
    const DURATION: f32 = vmux_ui::motion::Motion::LAYOUT_MS as f32 / 1000.0;

    #[allow(clippy::too_many_arguments)]
    fn start(
        url_only: bool,
        hide: bool,
        hide_url: bool,
        started: std::time::Duration,
        header_start: f32,
        side_sheet_start: f32,
        (pad_top_start, pad_left_start, gap_start): (f32, f32, f32),
        previous: Option<&Self>,
        settings: &LayoutSettings,
    ) -> Self {
        let side_sheet_open_width =
            crate::event::SideSheetResizeEvent::live(settings.side_sheet.width).clamped();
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
                settings.window.pad_top()
            } else {
                0.0
            },
            pad_left_end: if url_only {
                previous
                    .map(|transition| transition.pad_left_end)
                    .unwrap_or(pad_left_start)
            } else if hide {
                settings.window.pad_left()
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
    settings: Res<LayoutSettings>,
    hidden_windows: Query<(), With<LayoutHidden>>,
    transitions: Query<(), With<LayoutTransition>>,
    mut window_q: Query<(&HostWindow, &mut Node), With<VmuxWindow>>,
) {
    for (host, mut node) in &mut window_q {
        if transitions.contains(host.0) {
            continue;
        }
        let (top, left) = if hidden_windows.contains(host.0) {
            (settings.window.pad_top(), settings.window.pad_left())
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

fn handle_visibility_requests(
    mut reader: MessageReader<ToggleLayoutRequest>,
    mut url_reader: MessageReader<ToggleUrlBarRequest>,
    url_hidden: Query<(), With<UrlBarHidden>>,
    existing: Query<&LayoutTransition>,
    settings: Res<LayoutSettings>,
    time: Res<Time>,
    focused_window: crate::window::FocusedWindow,
    hidden_windows: Query<(), With<LayoutHidden>>,
    header_q: Query<(Entity, &Node), With<Header>>,
    sidesheet_q: Query<(Entity, &SideSheetPosition, &Node), With<SideSheet>>,
    roots: Query<(&HostWindow, &Node), With<VmuxWindow>>,
    hierarchy: crate::window::WindowHierarchy,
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
        let hide = if url_only {
            hidden_windows.contains(window)
        } else {
            !hidden_windows.contains(window)
        };
        let hide_url = if url_only {
            !url_hidden.contains(window)
        } else {
            hide
        };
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
        let header_start = header_q
            .iter()
            .find(|(entity, _)| hierarchy.get(*entity) == Some(window))
            .and_then(|(_, node)| match node.height {
                Val::Px(height) => Some(height),
                _ => None,
            })
            .unwrap_or(if hide { CEF_RESERVED_HEIGHT_PX } else { 0.0 });
        let side_sheet_start = sidesheet_q
            .iter()
            .find(|(entity, position, _)| {
                **position == SideSheetPosition::Left && hierarchy.get(*entity) == Some(window)
            })
            .and_then(|(_, _, node)| match node.width {
                Val::Px(width) => Some(width),
                _ => None,
            })
            .unwrap_or_default();
        let (pad_top_start, pad_left_start, gap_start) = roots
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
            .unwrap_or_default();
        let previous = url_only.then(|| existing.get(window).ok()).flatten();
        let transition = LayoutTransition::start(
            url_only,
            hide,
            hide_url,
            time.elapsed(),
            header_start,
            side_sheet_start,
            (pad_top_start, pad_left_start, gap_start),
            previous,
            &settings,
        );
        let open_header = transition.header_end > 0.0;
        commands.entity(window).insert(transition);
        if open_header {
            for (entity, _) in &header_q {
                if hierarchy.get(entity) == Some(window) {
                    commands.entity(entity).insert(Open);
                }
            }
        }
        if !url_only && !hide {
            for (entity, position, _) in &sidesheet_q {
                if *position == SideSheetPosition::Left && hierarchy.get(entity) == Some(window) {
                    commands.entity(entity).insert(Open);
                }
            }
        }
    }
}

fn animate(
    time: Res<Time>,
    clock: Res<Clock>,
    mut transitions: Query<(Entity, &mut LayoutTransition), With<Window>>,
    mut layout: ParamSet<(
        Query<(Entity, &mut Node), With<Header>>,
        Query<(Entity, &SideSheetPosition, &mut Node), With<SideSheet>>,
        Query<(&HostWindow, &mut Node), With<VmuxWindow>>,
    )>,
    hierarchy: crate::window::WindowHierarchy,
    mut commands: Commands,
) {
    for (window, mut transition) in &mut transitions {
        let progress = LayoutTransitionMut(&mut transition).progress(time.elapsed());
        let header_end = transition.header_end;
        let side_sheet_end = transition.side_sheet_end;
        let pad_top_end = transition.pad_top_end;
        let pad_left_end = transition.pad_left_end;
        {
            let mut headers = layout.p0();
            for (entity, mut node) in &mut headers {
                if hierarchy.get(entity) == Some(window) {
                    node.height = Val::Px(LayoutTransitionMut::value(
                        transition.header_start,
                        header_end,
                        progress,
                    ));
                }
            }
        }
        {
            let mut side_sheets = layout.p1();
            for (entity, position, mut node) in &mut side_sheets {
                if *position == SideSheetPosition::Left && hierarchy.get(entity) == Some(window) {
                    node.width = Val::Px(LayoutTransitionMut::value(
                        transition.side_sheet_start,
                        side_sheet_end,
                        progress,
                    ));
                }
            }
        }
        {
            let mut roots = layout.p2();
            for (host, mut node) in &mut roots {
                if host.0 == window {
                    node.column_gap = Val::Px(LayoutTransitionMut::value(
                        transition.gap_start,
                        transition.gap_end,
                        progress,
                    ));
                    node.padding.top = Val::Px(LayoutTransitionMut::value(
                        transition.pad_top_start,
                        pad_top_end,
                        progress,
                    ));
                    node.padding.left = Val::Px(LayoutTransitionMut::value(
                        transition.pad_left_start,
                        pad_left_end,
                        progress,
                    ));
                }
            }
        }
        if LayoutTransitionMut(&mut transition).complete() {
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
                    std::time::Duration::from_millis(16),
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
            started: std::time::Duration::ZERO,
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

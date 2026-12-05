use std::time::{Duration, Instant};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::{CliInvocation, CliResult};
use vmux_ecs::{OperationState, Order};
use vmux_job::JobWake;

use crate::driver::tui::{LiveProgress, Terminal, TerminalSession};
use crate::signals::Signals;
use crate::tui_render::builder::{BuilderStepState, BuilderTab, BuilderView, render_frame};
use crate::tui_render::{
    CleanPrompt, Cockpit, CockpitFrame, CockpitInput, CockpitSet, CockpitViewport, PromptFrame,
    RenderedFrame, TerminalKey, TerminalMode,
};
use crate::{Completed, Running, Step};

use super::{
    CleanConfirming, CockpitActive, FailedDiagnostic, Hud, HudSession, LockWaitTiming,
    PromptActive, StepTiming, TuiSet,
};

pub(super) struct BuilderSessionPlugin;

impl bevy_app::Plugin for BuilderSessionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (activate, drive_terminal)
                .chain()
                .in_set(TuiSet::Interactive),
        )
        .add_systems(Update, handle_keys.in_set(CockpitSet::Input))
        .add_systems(Update, render.in_set(CockpitSet::Render))
        .add_systems(
            Update,
            (flush_interactive, teardown).chain().in_set(TuiSet::Flush),
        );
    }
}

#[derive(Component)]
pub(crate) struct BuilderActive(pub(super) Entity);

fn is_builder_command(invocation: &CliInvocation) -> bool {
    matches!(
        invocation.command.as_str(),
        "dx.build" | "dx.desktop" | "dx.run" | "dx.test" | "dx.lint"
    )
}

fn is_verbose_env() -> bool {
    std::env::var_os("VMUX_VERBOSE")
        .is_some_and(|v| !v.is_empty() && v != "0" && !v.eq_ignore_ascii_case("false"))
}

type BuilderCandidates<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static CliInvocation, &'static mut HudSession),
    (
        Without<BuilderActive>,
        Without<CockpitActive>,
        Without<PromptActive>,
        Without<CliResult>,
    ),
>;

fn activate(
    mut candidates: BuilderCandidates,
    mode: Res<TerminalMode>,
    wake: Res<JobWake>,
    mut hud: ResMut<Hud>,
    mut commands: Commands,
) {
    if !mode.interactive || is_verbose_env() {
        return;
    }
    for (root, invocation, mut session) in &mut candidates {
        if session.silent || !is_builder_command(invocation) {
            continue;
        }
        session.header_shown = true;
        LiveProgress::reset_feed();
        LiveProgress::set_builder_tui(true);
        LiveProgress::set_quiet(true);
        hud.writer.stop_ticker();
        hud.writer.clear_transient();
        let (cols, rows) = Terminal::size();
        let view = commands
            .spawn((
                BuilderView::default(),
                crate::tui_render::builder_feed::BuildFeedSnapshot::default(),
                CockpitViewport { cols, rows },
                CockpitFrame(0),
                RenderedFrame::default(),
                ChildOf(root),
            ))
            .id();
        commands.entity(root).insert(BuilderActive(view));
        wake.0.wake_by_ref();
    }
}

fn handle_keys(
    mut keys: MessageReader<TerminalKey>,
    mut views: Query<&mut BuilderView>,
    mut mode: ResMut<TerminalMode>,
) {
    if views.is_empty() {
        return;
    }
    let snapshot = LiveProgress::snapshot();
    for TerminalKey(input) in keys.read() {
        for mut view in &mut views {
            match *input {
                CockpitInput::Tab | CockpitInput::Right => {
                    view.tab = view.tab.next();
                }
                CockpitInput::Left => {
                    view.tab = view.tab.prev();
                }
                CockpitInput::FocusSpaces => {
                    view.tab = BuilderTab::Overview;
                }
                CockpitInput::FocusActions => {
                    view.tab = BuilderTab::Diagnostics;
                }
                CockpitInput::FocusThemes => {
                    view.tab = BuilderTab::Logs;
                }
                CockpitInput::Up => match view.tab {
                    BuilderTab::Diagnostics => {
                        view.selected_diag = view.selected_diag.saturating_sub(1);
                    }
                    BuilderTab::Logs => {
                        view.follow_logs = false;
                        view.log_scroll = view.log_scroll.saturating_sub(1);
                    }
                    BuilderTab::Overview => {}
                },
                CockpitInput::Down => match view.tab {
                    BuilderTab::Diagnostics => {
                        let max = snapshot.diagnostics.len().saturating_sub(1);
                        view.selected_diag = (view.selected_diag + 1).min(max);
                    }
                    BuilderTab::Logs => {
                        let max = snapshot.logs.len().saturating_sub(1);
                        if view.log_scroll + 1 >= max {
                            view.follow_logs = true;
                            view.log_scroll = max;
                        } else {
                            view.follow_logs = false;
                            view.log_scroll += 1;
                        }
                    }
                    BuilderTab::Overview => {}
                },
                CockpitInput::FilterErrors => {
                    view.errors_only = !view.errors_only;
                    view.selected_diag = 0;
                }
                CockpitInput::ToggleFollow => {
                    view.follow_logs = !view.follow_logs;
                }
                CockpitInput::ThemeNext => {
                    mode.theme = mode.theme.next();
                }
                CockpitInput::ThemePrev => {
                    mode.theme = mode.theme.prev();
                }
                CockpitInput::Quit => {
                    view.canceling = true;
                    Signals::request_interrupt();
                }
                _ => {}
            }
        }
    }
}

type BuilderSteps<'w, 's> = Query<
    'w,
    's,
    (
        &'static Name,
        &'static ChildOf,
        Option<&'static Order>,
        Has<Running>,
        Has<Completed>,
        &'static OperationState,
        Option<&'static StepTiming>,
    ),
    With<Step>,
>;

fn render(
    mut views: Query<(
        &ChildOf,
        &BuilderView,
        &CockpitViewport,
        &CockpitFrame,
        &mut RenderedFrame,
    )>,
    sessions: Query<&HudSession>,
    steps: BuilderSteps,
    locks: Query<(
        &LockWaitTiming,
        Option<&crate::driver::debug::AcquireTarget>,
    )>,
    mode: Res<TerminalMode>,
) {
    if views.is_empty() {
        return;
    }
    let feed = LiveProgress::snapshot();
    let lock_wait = locks.iter().find_map(|(timing, target)| {
        if !timing.announced {
            return None;
        }
        let path = target
            .map(|t| TerminalMode::compact_path(&t.target, 32))
            .unwrap_or_else(|| "target".to_string());
        Some((path, timing.started.elapsed()))
    });

    for (parent, view, viewport, frame, mut rendered) in &mut views {
        let root = parent.parent();
        let Ok(session) = sessions.get(root) else {
            continue;
        };
        let mut step_rows: Vec<(u32, String, BuilderStepState, Option<Duration>)> = Vec::new();
        for (name, step_parent, order, running, completed, state, timing) in &steps {
            if step_parent.parent() != root {
                continue;
            }
            let step_state = if *state == OperationState::Failed {
                BuilderStepState::Failed
            } else if completed {
                BuilderStepState::Done
            } else if running {
                BuilderStepState::Running
            } else {
                BuilderStepState::Pending
            };
            let elapsed = timing.map(|t| t.finished.unwrap_or_else(|| t.started.elapsed()));
            step_rows.push((
                order.map(|o| o.0).unwrap_or(u32::MAX),
                name.as_str().to_string(),
                step_state,
                elapsed,
            ));
        }
        step_rows.sort_by_key(|row| row.0);
        let ordered: Vec<(String, BuilderStepState, Option<Duration>)> = step_rows
            .into_iter()
            .map(|(_, name, st, dur)| (name, st, dur))
            .collect();
        let lock_ref = lock_wait
            .as_ref()
            .map(|(path, elapsed)| (path.as_str(), *elapsed));
        let frame_str = render_frame(
            *mode,
            viewport.cols,
            viewport.rows,
            frame.0,
            view,
            &session.command,
            session.branch.as_deref(),
            session.profile.as_deref(),
            session.commit.as_deref(),
            Instant::now().saturating_duration_since(session.started),
            session.free_bytes,
            lock_ref,
            &ordered,
            &feed,
        );
        rendered.0 = frame_str;
    }
}

fn teardown(
    finished: Query<(Entity, &BuilderActive), With<CliResult>>,
    mut session: ResMut<TerminalSession>,
    mut commands: Commands,
) {
    for (root, active) in &finished {
        session.deactivate();
        LiveProgress::set_builder_tui(false);
        LiveProgress::set_quiet(false);
        commands.entity(active.0).try_despawn();
        commands.entity(root).remove::<BuilderActive>();
    }
}

type CockpitViews<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static mut CockpitViewport,
        &'static mut CockpitFrame,
    ),
    (With<Cockpit>, Without<BuilderView>),
>;

type BuilderViews<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static mut CockpitViewport,
        &'static mut CockpitFrame,
    ),
    (With<BuilderView>, Without<Cockpit>),
>;

#[allow(clippy::too_many_arguments)]
fn drive_terminal(
    mut cockpits: CockpitViews,
    mut builders: BuilderViews,
    mut prompts: Query<(Entity, &ChildOf, &mut PromptFrame), With<CleanPrompt>>,
    mut mode: ResMut<TerminalMode>,
    mut session: ResMut<TerminalSession>,
    wake: Res<JobWake>,
    mut keys: MessageWriter<TerminalKey>,
    mut commands: Commands,
) {
    let alt_screen = !cockpits.is_empty() || !builders.is_empty();
    if !alt_screen && prompts.is_empty() {
        session.deactivate();
        return;
    }
    if let Err(error) = session.ensure_active(alt_screen, wake.0.clone()) {
        fail_interactive(
            &cockpits,
            &prompts,
            format!("Failed to initialize TUI: {error}"),
            &mut session,
            &mut commands,
        );
        return;
    }
    let (cols, rows) = Terminal::size();
    mode.width = cols;
    for (_, _, mut viewport, mut frame) in &mut cockpits {
        viewport.cols = cols;
        viewport.rows = rows;
        frame.0 = frame.0.wrapping_add(1);
    }
    for (_, _, mut viewport, mut frame) in &mut builders {
        viewport.cols = cols;
        viewport.rows = rows;
        frame.0 = frame.0.wrapping_add(1);
    }
    for (_, _, mut frame) in &mut prompts {
        frame.0 = frame.0.wrapping_add(1);
    }
    match session.poll_keys() {
        Ok(polled) => {
            for input in polled {
                keys.write(TerminalKey(input));
            }
        }
        Err(error) => {
            fail_interactive(
                &cockpits,
                &prompts,
                error.to_string(),
                &mut session,
                &mut commands,
            );
        }
    }
}

fn fail_interactive(
    cockpits: &CockpitViews,
    prompts: &Query<(Entity, &ChildOf, &mut PromptFrame), With<CleanPrompt>>,
    message: String,
    session: &mut TerminalSession,
    commands: &mut Commands,
) {
    session.deactivate();
    for (entity, parent, _, _) in cockpits {
        commands.entity(entity).despawn();
        commands
            .entity(parent.parent())
            .remove::<CockpitActive>()
            .insert((FailedDiagnostic(message.clone()), CliResult(Ok(1))));
    }
    for (entity, parent, _) in prompts {
        commands.entity(entity).despawn();
        commands
            .entity(parent.parent())
            .remove::<(CleanConfirming, PromptActive)>()
            .insert((FailedDiagnostic(message.clone()), CliResult(Ok(1))));
    }
}

fn flush_interactive(
    cockpits: Query<&RenderedFrame, (With<Cockpit>, Without<BuilderView>)>,
    builders: Query<&RenderedFrame, (With<BuilderView>, Without<Cockpit>)>,
    prompts: Query<&RenderedFrame, With<CleanPrompt>>,
    mut session: ResMut<TerminalSession>,
) {
    if let Some(frame) = cockpits.iter().next() {
        session.flush_screen(&frame.0);
    } else if let Some(frame) = builders.iter().next() {
        session.flush_screen(&frame.0);
    } else if let Some(frame) = prompts.iter().next() {
        session.flush_inline(&frame.0);
    }
}

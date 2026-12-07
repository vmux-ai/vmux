use std::ffi::OsString;
use std::path::PathBuf;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::{CliInvocation, CliResult};
use vmux_ecs::{CreatedAt, Operation, OperationState, Order};
use vmux_job::{JobRequest, JobWake};
use vmux_tui_dom::{ThemePreset, ThemeStore};

use crate::driver::debug::{Flight, Task};
use crate::driver::tui::{InspectCockpit, Terminal, TerminalSession};
use crate::signals::Signals;
use crate::steps::StorageCleanStep;
use crate::tui_render::{
    CleanPrompt, Cockpit, CockpitAction, CockpitDecided, CockpitFocus, CockpitFrame, CockpitLayout,
    CockpitPanel, CockpitProfile, CockpitSelection, CockpitStatus, CockpitStorage, CockpitViewport,
    CockpitWorktree, NoticeStyle, PromptDecided, PromptFrame, PromptSelection, RenderedFrame,
    TerminalKey, TerminalMode,
};
use crate::{Predecessor, Step, Tail};

use super::{
    CleanConfirming, CleanPreviewed, CockpitActive, FailedDiagnostic, FinishedInspections, Hud,
    HudSession, IncomingCockpits, InspectJob, PromptActive, TuiSet,
};

pub(super) struct CockpitSessionPlugin;

impl bevy_app::Plugin for CockpitSessionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (start, open, cancel).chain().in_set(TuiSet::Cockpit),
        )
        .add_systems(
            Update,
            (prompt_clean, cancel_prompt).chain().in_set(TuiSet::Prompt),
        )
        .add_systems(Update, drive_terminal.in_set(TuiSet::Interactive))
        .add_systems(
            Update,
            (persist_theme, flush_interactive, finish, finish_prompt)
                .chain()
                .in_set(TuiSet::Flush),
        );
    }
}

fn start(
    requests: IncomingCockpits,
    mut mode: ResMut<TerminalMode>,
    mut hud: ResMut<Hud>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    if cfg!(feature = "runtime-cli") {
        return;
    }
    for (entity, invocation) in &requests {
        if !invocation.is("dx.tui") {
            continue;
        }
        if invocation.flag("list-themes") {
            let output = mode.theme().theme_list(mode.theme);
            hud.writer.write_stdout(&output);
            commands.entity(entity).insert(CliResult::default());
            continue;
        }
        if let Some(name) = invocation.value("theme") {
            let Some(preset) = ThemePreset::parse(name) else {
                commands
                    .entity(entity)
                    .insert(CliResult(Err(format!("Unknown TUI theme: {name}"))));
                continue;
            };
            mode.theme = preset;
            hud.saved_theme = preset;
            if let Err(error) = ThemeStore::save(preset) {
                commands
                    .entity(entity)
                    .insert(CliResult(Err(format!("Failed to save TUI theme: {error}"))));
                continue;
            }
            if !mode.interactive {
                hud.writer
                    .write_stdout(&format!("CLI TUI theme set to {}\n", preset.id()));
                commands.entity(entity).insert(CliResult::default());
                continue;
            }
        }
        if !mode.interactive {
            commands.entity(entity).insert(CliResult(Err(
                "Interactive TUI requires a terminal (TTY); run explicit subcommands like vmux desktop, vmux build, or vmux cache status".into(),
            )));
            continue;
        }
        let root = match invocation.value_os("root") {
            Some(path) => PathBuf::from(path),
            None => match std::env::current_dir() {
                Ok(path) => path,
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(CliResult(Err(error.to_string())));
                    continue;
                }
            },
        };
        let job = InspectCockpit { root };
        let (task, flight) = Task::new(job.clone(), None, Vec::new(), wake.0.clone());
        let child = commands
            .spawn((
                Operation::bundle("dx.tui.inspect").unwrap().running(),
                JobRequest(task),
                flight,
                job,
                ChildOf(entity),
            ))
            .id();
        commands.entity(entity).insert(InspectJob(child));
        wake.0.wake_by_ref();
    }
}

fn open(
    results: FinishedInspections,
    requests: Query<&InspectJob, Without<CliResult>>,
    mut commands: Commands,
) {
    for (job_entity, result, owner, parent) in &results {
        let root = parent.parent();
        let Ok(handle) = requests.get(root) else {
            commands.entity(job_entity).despawn();
            continue;
        };
        if handle.0 != job_entity || !owner.accepts(Some(parent)) {
            commands.entity(job_entity).despawn();
            continue;
        }
        commands.entity(job_entity).despawn();
        commands.entity(root).remove::<InspectJob>();
        let facts = match &result.0 {
            Ok(report) => match &report.result {
                Ok(facts) => facts.clone(),
                Err(error) => {
                    let message = error.to_string();
                    if !message.is_empty() {
                        commands.entity(root).insert(FailedDiagnostic(message));
                    }
                    commands
                        .entity(root)
                        .insert(CliResult(Ok(error.code() as u8)));
                    continue;
                }
            },
            Err(error) => {
                commands.entity(root).insert(CliResult(Err(error.clone())));
                continue;
            }
        };
        let (cols, rows) = Terminal::size();
        let current = facts
            .worktrees
            .iter()
            .position(|entry| entry.3)
            .unwrap_or(0);
        let cockpit = commands
            .spawn((
                Cockpit,
                ChildOf(root),
                CockpitFocus(CockpitPanel::Actions),
                CockpitSelection {
                    action_index: 0,
                    worktree_index: current,
                },
                CockpitProfile::Dev,
                CockpitLayout {
                    zoomed: false,
                    sidebar_open: true,
                    leader_active: false,
                },
                CockpitFrame(0),
                CockpitStatus(None),
                CockpitStorage(facts.free_bytes),
                CockpitViewport { cols, rows },
                RenderedFrame::default(),
            ))
            .id();
        for (idx, (display, branch, path, is_current, dirty)) in
            facts.worktrees.into_iter().enumerate()
        {
            commands.spawn((
                Name::new(display),
                Order(idx as u32),
                CockpitWorktree {
                    branch,
                    path,
                    current: is_current,
                    dirty,
                },
                ChildOf(cockpit),
            ));
        }
        commands.entity(root).insert(CockpitActive(cockpit));
    }
}

fn cancel(
    inspecting: Query<(Entity, &InspectJob), Without<CliResult>>,
    mut jobs: Query<(&Flight, &mut OperationState), With<InspectCockpit>>,
    active: Query<(Entity, &CockpitActive), Without<CliResult>>,
    mut session: ResMut<TerminalSession>,
    mut commands: Commands,
) {
    let Some(signal) = Signals::pending() else {
        return;
    };
    for (entity, handle) in &inspecting {
        let Ok((flight, mut state)) = jobs.get_mut(handle.0) else {
            continue;
        };
        *state = OperationState::Canceled;
        if !flight.pending() {
            commands.entity(handle.0).despawn();
            commands
                .entity(entity)
                .remove::<InspectJob>()
                .insert(CliResult(Ok((128 + signal) as u8)));
        }
    }
    for (root, handle) in &active {
        session.deactivate();
        commands.entity(handle.0).despawn();
        commands
            .entity(root)
            .remove::<CockpitActive>()
            .insert(CliResult(Ok((128 + signal) as u8)));
    }
}

fn prompt_clean(
    mut previews: MessageReader<CleanPreviewed>,
    mode: Res<TerminalMode>,
    existing: Query<(), With<CleanConfirming>>,
    mut hud: ResMut<Hud>,
    mut commands: Commands,
) {
    for preview in previews.read() {
        if !mode.interactive || preview.reclaimable_count == 0 || existing.contains(preview.root) {
            continue;
        }
        hud.live_session_active = false;
        hud.expanded = false;
        hud.writer.stop_ticker();
        hud.writer.clear_transient();
        let prompt = commands
            .spawn((
                CleanPrompt {
                    reclaimable_count: preview.reclaimable_count,
                    free_bytes: preview.free_bytes,
                    cache_bytes: preview.cache_bytes,
                    targets: preview.targets.clone(),
                },
                PromptSelection(true),
                PromptFrame(0),
                RenderedFrame::default(),
                ChildOf(preview.root),
            ))
            .id();
        commands
            .entity(preview.root)
            .insert((CleanConfirming, PromptActive(prompt)));
    }
}

fn cancel_prompt(
    active: Query<(Entity, &PromptActive), With<CleanConfirming>>,
    mut session: ResMut<TerminalSession>,
    mut commands: Commands,
) {
    if Signals::pending().is_none() {
        return;
    }
    for (root, handle) in &active {
        session.deactivate();
        commands.entity(handle.0).despawn();
        commands
            .entity(root)
            .remove::<(CleanConfirming, PromptActive)>();
    }
}

#[allow(clippy::too_many_arguments)]
fn drive_terminal(
    mut cockpits: Query<(Entity, &ChildOf, &mut CockpitViewport, &mut CockpitFrame), With<Cockpit>>,
    mut prompts: Query<(Entity, &ChildOf, &mut PromptFrame), With<CleanPrompt>>,
    mut mode: ResMut<TerminalMode>,
    hud: Res<Hud>,
    mut session: ResMut<TerminalSession>,
    wake: Res<JobWake>,
    mut keys: MessageWriter<TerminalKey>,
    mut commands: Commands,
) {
    let has_cockpit = !cockpits.is_empty();
    let has_prompt = !prompts.is_empty();
    if !has_cockpit && !has_prompt {
        if !hud.live_session_active {
            session.deactivate();
        }
        return;
    }
    if let Err(error) = session.ensure_active(has_cockpit, wake.0.clone()) {
        InteractiveFailure(format!("Failed to initialize TUI: {error}")).apply(
            &cockpits,
            &prompts,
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
            InteractiveFailure(error.to_string()).apply(
                &cockpits,
                &prompts,
                &mut session,
                &mut commands,
            );
        }
    }
}

struct InteractiveFailure(String);

impl InteractiveFailure {
    fn apply(
        self,
        cockpits: &Query<
            (Entity, &ChildOf, &mut CockpitViewport, &mut CockpitFrame),
            With<Cockpit>,
        >,
        prompts: &Query<(Entity, &ChildOf, &mut PromptFrame), With<CleanPrompt>>,
        session: &mut TerminalSession,
        commands: &mut Commands,
    ) {
        session.deactivate();
        for (entity, parent, _, _) in cockpits {
            commands.entity(entity).despawn();
            commands
                .entity(parent.parent())
                .remove::<CockpitActive>()
                .insert((FailedDiagnostic(self.0.clone()), CliResult(Ok(1))));
        }
        for (entity, parent, _) in prompts {
            commands.entity(entity).despawn();
            commands
                .entity(parent.parent())
                .remove::<(CleanConfirming, PromptActive)>()
                .insert((FailedDiagnostic(self.0.clone()), CliResult(Ok(1))));
        }
    }
}

fn persist_theme(
    mode: Res<TerminalMode>,
    mut hud: ResMut<Hud>,
    mut statuses: Query<&mut CockpitStatus, With<Cockpit>>,
) {
    if statuses.is_empty() || mode.theme == hud.saved_theme {
        return;
    }
    hud.saved_theme = mode.theme;
    let notice = match ThemeStore::save(mode.theme) {
        Ok(()) => None,
        Err(error) => Some(format!("Theme preview only (save failed: {error})")),
    };
    for mut status in &mut statuses {
        status.0 = notice.clone();
    }
}

fn flush_interactive(
    cockpits: Query<&RenderedFrame, With<Cockpit>>,
    prompts: Query<&RenderedFrame, With<CleanPrompt>>,
    mut session: ResMut<TerminalSession>,
) {
    if let Some(frame) = cockpits.iter().next() {
        session.flush_screen(&frame.0);
    } else if let Some(frame) = prompts.iter().next() {
        session.flush_inline(&frame.0);
    }
}

fn finish(
    mut decisions: MessageReader<CockpitDecided>,
    mut requests: Query<
        (&mut CliInvocation, &CockpitActive, Option<&mut HudSession>),
        Without<CliResult>,
    >,
    mut mode: ResMut<TerminalMode>,
    mut hud: ResMut<Hud>,
    mut session: ResMut<TerminalSession>,
    mut commands: Commands,
) {
    for decision in decisions.read() {
        let Ok((mut invocation, handle, hud_session)) = requests.get_mut(decision.root) else {
            continue;
        };
        session.deactivate();
        commands.entity(handle.0).despawn();
        commands.entity(decision.root).remove::<CockpitActive>();
        mode.theme = decision.theme;
        let Some(command_id) = decision.action.command_id() else {
            if mode.interactive {
                let theme = mode.theme();
                hud.writer.write_block(&format!(
                    "  {}  {}\n",
                    theme.accent("✦"),
                    theme.muted("See you next build.")
                ));
            }
            commands.entity(decision.root).insert(CliResult::default());
            continue;
        };
        invocation.command = command_id.into();
        if let Some(root_path) = &decision.path {
            invocation
                .arguments
                .insert("root".into(), vec![root_path.clone().into_os_string()]);
        }
        if let Some(branch) = &decision.branch {
            invocation
                .arguments
                .insert("branch".into(), vec![OsString::from(branch)]);
        } else {
            invocation.arguments.remove("branch");
        }
        if decision.action.uses_profile() {
            invocation.arguments.insert(
                "build-profile".into(),
                vec![OsString::from(decision.profile.as_str())],
            );
        }
        if decision.action == CockpitAction::Desktop {
            invocation.command = "dx.run".into();
        }
        if let Some(mut hud_session) = hud_session {
            hud_session.retarget(&invocation);
        }
    }
}

fn finish_prompt(
    mut decisions: MessageReader<PromptDecided>,
    mut roots: Query<(&mut Tail, &PromptActive), With<CleanConfirming>>,
    mut hud: ResMut<Hud>,
    mut session: ResMut<TerminalSession>,
    mode: Res<TerminalMode>,
    mut commands: Commands,
) {
    for decision in decisions.read() {
        let Ok((mut tail, handle)) = roots.get_mut(decision.root) else {
            continue;
        };
        session.deactivate();
        commands.entity(handle.0).despawn();
        commands
            .entity(decision.root)
            .remove::<(CleanConfirming, PromptActive)>();
        if decision.confirmed {
            let mut step = commands.spawn((
                Step,
                Name::new("Clean build cache"),
                StorageCleanStep {
                    apply: true,
                    allowed_targets: Some(decision.targets.clone()),
                },
                OperationState::Pending,
                CreatedAt::now(),
                ChildOf(decision.root),
                crate::Attempt(1),
            ));
            if let Some(previous) = tail.0 {
                step.insert(Predecessor(previous));
            }
            tail.0 = Some(step.id());
        } else if mode.interactive {
            let line =
                mode.notice_line(NoticeStyle::Detail, "Kept preview only; no caches deleted.");
            hud.writer.write_block(&line);
        }
    }
}

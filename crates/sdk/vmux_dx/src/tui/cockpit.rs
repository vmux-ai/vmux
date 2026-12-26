use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::cli::{CliArgOsValue, CliArgValue, CliFlag, CliInvocation, CliOutcome};
use vmux_ecs::{OperationBundle, OperationState, Order};
use vmux_job::{BlockingSubmit, BlockingTaskFailed, JobWake, Lane};

use crate::debug::jobs::{Flight, FlightPending, Guard};
use crate::environment::ProcessEnvironment;
use crate::tui_render::{
    CleanPrompt, Cockpit, CockpitAction, CockpitDecided, CockpitFocus, CockpitFrame, CockpitLayout,
    CockpitPanel, CockpitProfile, CockpitSelection, CockpitStatus, CockpitStorage, CockpitViewport,
    CockpitWorktree, PromptFrame, RenderedFrame, TerminalKey, TerminalMode,
};
use crate::tui_theme::{ThemePreset, ThemeSurface};

use super::inspect::{CockpitFacts, InspectCockpit, InspectOutcome, InspectParent};
use super::preferences::DxThemePrefs;
use super::{
    CleanConfirming, CockpitActive, FailedDiagnostic, FlushSet, Hud, HudSession, InspectJob,
    PromptActive, TerminalIo, TuiSet,
};

pub(super) struct CockpitSessionPlugin;

impl bevy_app::Plugin for CockpitSessionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (start, open, cancel).chain().in_set(TuiSet::Cockpit),
        )
        .add_systems(Update, drive_terminal.in_set(TuiSet::Interactive))
        .add_systems(
            Update,
            (persist_theme, flush_interactive, finish)
                .chain()
                .in_set(FlushSet::Cockpit),
        );
    }
}

fn start(
    requests: Query<
        (Entity, &CliInvocation),
        (
            Without<InspectJob>,
            Without<CockpitActive>,
            Without<CliOutcome>,
        ),
    >,
    mut mode: Single<&mut TerminalMode>,
    mut hud: Single<&mut Hud>,
    mut output: TerminalIo,
    env: Res<ProcessEnvironment>,
    wake: Res<JobWake>,
    mut commands: Commands,
    mut submit: BlockingSubmit,
) {
    if cfg!(feature = "runtime-cli") {
        return;
    }
    for (entity, invocation) in &requests {
        if invocation.command != "dx.tui" {
            continue;
        }
        if CliFlag::from((invocation, "list-themes")).0 {
            let text = ThemeSurface(crate::tui_render::TerminalModeOps(**mode).theme())
                .theme_list(mode.theme);
            output.write_stdout(&text);
            commands.entity(entity).insert(CliOutcome::default());
            continue;
        }
        if let Some(name) = CliArgValue::from((invocation, "theme")).0 {
            let Some(preset) = ThemePreset::parse(name) else {
                commands
                    .entity(entity)
                    .insert(CliOutcome(Err(format!("Unknown TUI theme: {name}"))));
                continue;
            };
            mode.theme = preset;
            hud.saved_theme = preset;
            if let Err(error) = DxThemePrefs::new(&env.0).save(preset) {
                commands.entity(entity).insert(CliOutcome(Err(format!(
                    "Failed to save TUI theme: {error}"
                ))));
                continue;
            }
            if !mode.interactive {
                output.write_stdout(&format!("CLI TUI theme set to {}\n", preset.id()));
                commands.entity(entity).insert(CliOutcome::default());
                continue;
            }
        }
        if !mode.interactive {
            commands.entity(entity).insert(CliOutcome(Err(
                "Interactive TUI requires a terminal (TTY); run explicit subcommands like vmux desktop, vmux build, or vmux cache status".into(),
            )));
            continue;
        }
        let root = match CliArgOsValue::from((invocation, "root"))
            .0
            .map(PathBuf::from)
            .map_or_else(std::env::current_dir, Ok)
        {
            Ok(path) => path,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(CliOutcome(Err(error.to_string())));
                continue;
            }
        };
        let complete = Arc::new(AtomicBool::new(false));
        let flight = Flight(complete.clone());
        let guard = Arc::new(Guard::new(None, Vec::new(), complete, wake.0.clone(), None));
        let job = InspectCockpit { root };
        let child = commands
            .spawn((
                OperationBundle::named("dx.tui.inspect").running(),
                InspectParent(entity),
                flight,
                job.clone(),
                ChildOf(entity),
            ))
            .id();
        let spawned =
            submit.spawn_with_cancel(child, Lane::Process, move |cancel| InspectOutcome {
                result: CockpitFacts::try_from((job, cancel)),
                _guard: guard,
            });
        if spawned {
            commands.entity(entity).insert(InspectJob(child));
        } else {
            commands.entity(child).despawn();
        }
    }
}

fn open(
    results: Query<
        (
            Entity,
            Option<&InspectOutcome>,
            Option<&BlockingTaskFailed<InspectOutcome>>,
            &InspectParent,
            &ChildOf,
        ),
        Or<(
            With<InspectOutcome>,
            With<BlockingTaskFailed<InspectOutcome>>,
        )>,
    >,
    requests: Query<&InspectJob, Without<CliOutcome>>,
    mut commands: Commands,
) {
    for (job_entity, outcome, failed, submitted_parent, parent) in &results {
        let root = parent.parent();
        let valid = requests
            .get(root)
            .is_ok_and(|handle| handle.0 == job_entity && submitted_parent.0 == root);
        commands.entity(job_entity).despawn();
        if !valid {
            continue;
        }
        commands.entity(root).remove::<InspectJob>();
        let facts = match (outcome, failed) {
            (Some(InspectOutcome { result: Ok(f), .. }), _) => f.clone(),
            (Some(InspectOutcome { result: Err(e), .. }), _) => {
                let message = e.to_string();
                if !message.is_empty() {
                    commands.entity(root).insert(FailedDiagnostic(message));
                }
                commands.entity(root).insert(CliOutcome(Ok(e.code() as u8)));
                continue;
            }
            (None, Some(f)) => {
                commands
                    .entity(root)
                    .insert(CliOutcome(Err(f.error.to_string())));
                continue;
            }
            (None, None) => continue,
        };
        let (cols, rows) = crate::platform::TerminalSize::from(()).0;
        let current = facts.worktrees.iter().position(|e| e.3).unwrap_or(0);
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
        for (idx, (display, branch, path, current, dirty)) in
            facts.worktrees.into_iter().enumerate()
        {
            commands.spawn((
                Name::new(display),
                Order(idx as u32),
                CockpitWorktree {
                    branch,
                    path,
                    current,
                    dirty,
                },
                ChildOf(cockpit),
            ));
        }
        commands.entity(root).insert(CockpitActive(cockpit));
    }
}

fn cancel(
    inspecting: Query<(Entity, &InspectJob), Without<CliOutcome>>,
    mut jobs: Query<(&Flight, &mut OperationState), With<InspectCockpit>>,
    active: Query<(Entity, &CockpitActive), Without<CliOutcome>>,
    mut session: TerminalIo,
    mut commands: Commands,
) {
    let Some(signal) = crate::platform::SignalPending::from(()).0 else {
        return;
    };
    for (entity, handle) in &inspecting {
        let Ok((flight, mut state)) = jobs.get_mut(handle.0) else {
            continue;
        };
        *state = OperationState::Canceled;
        if !FlightPending::from(flight).0 {
            commands.entity(handle.0).despawn();
            let code = (128 + signal) as u8;
            commands
                .entity(entity)
                .remove::<InspectJob>()
                .insert(CliOutcome(Ok(code)));
        }
    }
    for (root, handle) in &active {
        session.deactivate();
        commands.entity(handle.0).despawn();
        let code = (128 + signal) as u8;
        commands
            .entity(root)
            .remove::<CockpitActive>()
            .insert(CliOutcome(Ok(code)));
    }
}

fn drive_terminal(
    mut interactive: InteractivePanels,
    mut mode: Single<&mut TerminalMode>,
    hud: Single<&Hud>,
    mut keys: MessageWriter<TerminalKey>,
) {
    let has_cockpit = !interactive.cockpits.is_empty();
    let has_prompt = !interactive.prompts.is_empty();
    if !has_cockpit && !has_prompt {
        if !hud.live_session_active {
            interactive.session.deactivate();
        }
        return;
    }
    if let Err(error) = interactive.session.ensure_active(has_cockpit) {
        interactive.fail(format!("Failed to initialize TUI: {error}"));
        return;
    }
    let (cols, rows) = crate::platform::TerminalSize::from(()).0;
    mode.width = cols;
    for (_, _, mut viewport, mut frame) in &mut interactive.cockpits {
        viewport.cols = cols;
        viewport.rows = rows;
        frame.0 = frame.0.wrapping_add(1);
    }
    for (_, _, mut frame) in &mut interactive.prompts {
        frame.0 = frame.0.wrapping_add(1);
    }
    match interactive.session.poll_keys() {
        Ok(polled) => {
            for input in polled {
                keys.write(TerminalKey(input));
            }
        }
        Err(error) => {
            interactive.fail(error.to_string());
        }
    }
}

#[derive(SystemParam)]
struct InteractivePanels<'w, 's> {
    cockpits: Query<
        'w,
        's,
        (
            Entity,
            &'static ChildOf,
            &'static mut CockpitViewport,
            &'static mut CockpitFrame,
        ),
        With<Cockpit>,
    >,
    prompts: Query<'w, 's, (Entity, &'static ChildOf, &'static mut PromptFrame), With<CleanPrompt>>,
    session: TerminalIo<'w, 's>,
    commands: Commands<'w, 's>,
}

impl InteractivePanels<'_, '_> {
    fn fail(&mut self, message: String) {
        self.session.deactivate();
        for (entity, parent, _, _) in &self.cockpits {
            self.commands.entity(entity).despawn();
            let result = (FailedDiagnostic(message.clone()), CliOutcome(Ok(1)));
            self.commands
                .entity(parent.parent())
                .remove::<CockpitActive>()
                .insert(result);
        }
        for (entity, parent, _) in &self.prompts {
            self.commands.entity(entity).despawn();
            let result = (FailedDiagnostic(message.clone()), CliOutcome(Ok(1)));
            self.commands
                .entity(parent.parent())
                .remove::<(CleanConfirming, PromptActive)>()
                .insert(result);
        }
    }
}

fn persist_theme(
    mode: Single<&TerminalMode>,
    mut hud: Single<&mut Hud>,
    env: Res<ProcessEnvironment>,
    mut statuses: Query<&mut CockpitStatus, With<Cockpit>>,
) {
    if statuses.is_empty() || mode.theme == hud.saved_theme {
        return;
    }
    hud.saved_theme = mode.theme;
    let notice = match DxThemePrefs::new(&env.0).save(mode.theme) {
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
    mut session: TerminalIo,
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
        Without<CliOutcome>,
    >,
    mut mode: Single<&mut TerminalMode>,
    mut io: TerminalIo,
    mut commands: Commands,
) {
    for decision in decisions.read() {
        let Ok((mut invocation, handle, hud_session)) = requests.get_mut(decision.root) else {
            continue;
        };
        io.deactivate();
        commands.entity(handle.0).despawn();
        commands.entity(decision.root).remove::<CockpitActive>();
        mode.theme = decision.theme;
        let Some(command_id) = decision.action.command_id() else {
            if mode.interactive {
                let theme = crate::tui_render::TerminalModeOps(**mode).theme();
                io.write_stderr(&format!(
                    "  {}  {}\n",
                    theme.accent("✦"),
                    theme.muted("See you next build.")
                ));
            }
            commands.entity(decision.root).insert(CliOutcome::default());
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
            let profile = crate::tui_render::CockpitProfileOps(decision.profile).as_str();
            invocation
                .arguments
                .insert("build-profile".into(), vec![OsString::from(profile)]);
        }
        if decision.action == CockpitAction::Desktop {
            invocation.command = "dx.run".into();
        }
        if let Some(mut s) = hud_session {
            let inv = &*invocation;
            let meta = super::HudCommandMeta::from((inv, false));
            (s.command, s.silent, s.started) = (meta.display, meta.silent, meta.started);
            s.branch = CliArgValue::from((inv, "branch")).0.map(str::to_owned);
            s.profile = CliArgValue::from((inv, "build-profile"))
                .0
                .map(str::to_owned);
        }
    }
}

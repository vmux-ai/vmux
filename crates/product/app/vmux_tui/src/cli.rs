use std::env;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_window::PrimaryWindow;
use vmux_contract::store::{WorkspaceSaveRequest, WorkspaceStore};
use vmux_ecs::cli::{CliArgOsValue, CliArgValue, CliArgValues, CliFlag, CliInvocation, CliOutcome};
use vmux_path::DirectoryTreeCreated;
use vmux_profile::{Paths, Profile, StateDirectory};
use vmux_shell::space::Space;
use vmux_store::{AutoSave, FilePath};

use vmux_ui::tui::theme::BarPosition;

use crate::page_host::PageLaunch;
use crate::platform::{
    ColorSupported, InteractiveTty, ProcessTuiEnv, StdoutWritten, TerminalDimensions, TuiEnvConfig,
};
use crate::service::bridge::TuiWindowRequest;
use crate::session::{TuiDisplay, TuiSessionPlugin};
use crate::start_tui::StartInitRequest;
use crate::terminal::TerminalDriver;
use crate::theme::{Theme, ThemeList, ThemePreset, ThemeStore};
use crate::tty_session::{
    TtySessionLaunchOptions, TtySessionPlugin, TtySessionProfile, TtyTerminalModes,
};
use crate::world::{DesktopConfig, TuiDetachRequest, TuiRuntimePlugin};

pub struct TuiPlugin;

impl Plugin for TuiPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .get_resource_or_insert_with(|| TuiEnvConfig::from(ProcessTuiEnv));
        app.add_systems(Update, (launch_interactive, launch_start, launch_pages));
    }
}

fn launch_interactive(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    tui_env: Res<TuiEnvConfig>,
    mut commands: Commands,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "dx.tui" {
            continue;
        }
        let cwd = match CliArgOsValue::from((invocation, "root")).0 {
            Some(path) => PathBuf::from(path),
            None => match env::current_dir() {
                Ok(path) => path,
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(CliOutcome(Err(error.to_string())));
                    continue;
                }
            },
        };
        let profile = CliArgValue::from((invocation, "profile"))
            .0
            .map(Profile::from)
            .unwrap_or_else(|| Profile::from(()));
        let config = DesktopConfig::from((cwd.as_path(), profile));
        let saved_theme = Option::<ThemePreset>::from(ThemeStore::default());
        let mut explicit_theme = saved_theme.is_some();
        let mut theme = saved_theme.unwrap_or_default();
        let color = ColorSupported::from(()).0;
        if CliFlag::from((invocation, "list-themes")).0 {
            let output = String::from(ThemeList(Theme::from((theme, color)), theme));
            let _ = StdoutWritten::from(output.as_str());
            commands.entity(entity).insert(CliOutcome::default());
            continue;
        }
        if let Some(name) = CliArgValue::from((invocation, "theme")).0 {
            let Ok(preset) = name.parse::<ThemePreset>() else {
                commands
                    .entity(entity)
                    .insert(CliOutcome(Err(format!("Unknown TUI theme: {name}"))));
                continue;
            };
            if let Err(error) = <()>::try_from(ThemeStore::from(preset)) {
                commands.entity(entity).insert(CliOutcome(Err(format!(
                    "Failed to save TUI theme: {error}"
                ))));
                continue;
            }
            theme = preset;
            explicit_theme = true;
            if !InteractiveTty::from(()).0 {
                let message = format!("CLI TUI theme set to {}\n", preset.as_ref());
                let _ = StdoutWritten::from(message.as_str());
                commands.entity(entity).insert(CliOutcome::default());
                continue;
            }
        }
        if !InteractiveTty::from(()).0 {
            commands.entity(entity).insert(CliOutcome(Err(
                "Interactive TUI requires a terminal (TTY); run explicit subcommands like vmux desktop, vmux build, or vmux cache status".into(),
            )));
            continue;
        }
        let launch_options = TtySessionLaunchOptions::from(invocation);
        let login_session = launch_options.login_session_flag || tui_env.login_session;
        if !login_session
            && tui_env.process_id.is_some()
            && !CliFlag::from((invocation, "inline")).0
            && <()>::try_from(TuiWindowRequest {
                cwd: cwd.clone(),
                theme: explicit_theme.then_some(theme),
                anchor: tui_env
                    .process_id
                    .as_deref()
                    .and_then(|value| value.parse().ok()),
            })
            .is_ok()
        {
            commands.entity(entity).insert(CliOutcome::default());
            continue;
        }
        let store_dir =
            PathBuf::from(StateDirectory(&Paths::from(config.profile.clone()))).join("tui");
        let _ = DirectoryTreeCreated::try_from(store_dir.as_path());
        let result = CliOutcome::from(TuiSessionLaunch {
            theme,
            explicit_theme,
            color,
            launch_options,
            config,
            store_dir,
        });
        commands.entity(entity).insert(result);
    }
}

fn launch_start(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut commands: Commands,
) {
    for (entity, invocation) in &invocations {
        let is_tui = match invocation.command.as_str() {
            "dx.tui.start" => true,
            "dx.start" => false,
            _ => continue,
        };
        let result = match StartInitRequest::try_from(invocation) {
            Err(error) => CliOutcome(Err(error)),
            Ok(init) => {
                let flag = |id: &str| CliFlag::from((invocation, id)).0;
                if is_tui && !InteractiveTty::from(()).0 {
                    CliOutcome(Err(
                        "vmux tui start requires a terminal (TTY); use vmux start for non-interactive CLI mode"
                            .into(),
                    ))
                } else if !is_tui && !InteractiveTty::from(()).0 && !flag("interactive") {
                    let summary = String::from(StartCliSummary(&init));
                    let _ = StdoutWritten::from(summary.as_str());
                    CliOutcome::default()
                } else {
                    CliOutcome::from(PageLaunch::from((init, !flag("no-mouse"))))
                }
            }
        };
        commands.entity(entity).insert(result);
    }
}

fn launch_pages(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut commands: Commands,
) {
    for (entity, invocation) in &invocations {
        if !matches!(
            invocation.command.as_str(),
            "dx.tui.git" | "dx.tui.edit" | "dx.tui.open"
        ) {
            continue;
        }
        let result = match PageLaunch::try_from(invocation) {
            Ok(launch) => CliOutcome::from(launch),
            Err(error) => CliOutcome(Err(error)),
        };
        commands.entity(entity).insert(result);
    }
}

impl From<&CliInvocation> for TtySessionLaunchOptions {
    fn from(invocation: &CliInvocation) -> Self {
        let flag = |id: &str| CliFlag::from((invocation, id)).0;
        Self {
            login_session_flag: flag("login-session"),
            no_mouse_flag: flag("no-mouse"),
            ascii_box_flag: flag("ascii"),
        }
    }
}

impl TryFrom<&CliInvocation> for StartInitRequest {
    type Error = String;

    fn try_from(invocation: &CliInvocation) -> Result<Self, Self::Error> {
        let raw_path = match CliArgOsValue::from((invocation, "path")).0 {
            Some(path) => {
                let candidate = PathBuf::from(path);
                if candidate.is_absolute() {
                    candidate
                } else {
                    env::current_dir()
                        .map_err(|error| error.to_string())?
                        .join(candidate)
                }
            }
            None => env::current_dir().map_err(|error| error.to_string())?,
        };
        let workspace = raw_path
            .canonicalize()
            .unwrap_or(raw_path)
            .to_string_lossy()
            .into_owned();
        let value = |id: &str| CliArgValue::from((invocation, id)).0;
        let prompt_parts = CliArgValues::from((invocation, "prompt")).0;
        let initial_prompt = (!prompt_parts.is_empty()).then(|| prompt_parts.join(" "));
        Ok(Self {
            workspace,
            agent: value("agent").map(str::to_string),
            model: value("model").map(str::to_string),
            mode: value("mode").map(str::to_string),
            resume: value("resume").map(str::to_string),
            resume_latest: CliFlag::from((invocation, "continue")).0,
            initial_prompt,
        })
    }
}

pub(crate) struct StartCliSummary<'a>(pub(crate) &'a StartInitRequest);

impl From<StartCliSummary<'_>> for String {
    fn from(summary: StartCliSummary<'_>) -> Self {
        let init = summary.0;
        let mut lines = vec![format!("workspace: {}", init.workspace)];
        if let Some(agent) = init.agent.as_deref() {
            lines.push(format!("agent: {agent}"));
        }
        if let Some(model) = init.model.as_deref() {
            lines.push(format!("model: {model}"));
        }
        if let Some(mode) = init.mode.as_deref() {
            lines.push(format!("mode: {mode}"));
        }
        if let Some(resume) = init.resume.as_deref() {
            lines.push(format!("resume: {resume}"));
        } else if init.resume_latest {
            lines.push("resume: latest".to_string());
        }
        if let Some(prompt) = init.initial_prompt.as_deref() {
            lines.push(format!("prompt: {prompt}"));
        }
        lines.push(
            "hint: run `vmux tui start` or `vmux start --interactive` in a TTY for the full-screen TUI"
                .to_string(),
        );
        format!("{}\n", lines.join("\n"))
    }
}

struct TuiSessionLaunch {
    theme: ThemePreset,
    explicit_theme: bool,
    color: bool,
    launch_options: TtySessionLaunchOptions,
    config: DesktopConfig,
    store_dir: PathBuf,
}

impl From<TuiSessionLaunch> for CliOutcome {
    fn from(launch: TuiSessionLaunch) -> Self {
        let (cols, rows) = TerminalDimensions::from(()).0;
        let mut app = App::new();
        app.add_plugins((
            TuiRuntimePlugin {
                cols,
                rows,
                store_root: launch.store_dir,
                config: launch.config,
                prefer_daemon: true,
            },
            TtySessionPlugin {
                login_session_flag: launch.launch_options.login_session_flag,
                no_mouse_flag: launch.launch_options.no_mouse_flag,
                ascii_box_flag: launch.launch_options.ascii_box_flag,
                environment: None,
            },
            TuiSessionPlugin {
                cols,
                rows,
                bar_position: BarPosition::from(ThemeStore::default()),
                sidebar_width: Option::<u16>::from(ThemeStore::default()),
                theme: launch.theme,
                explicit_theme: launch.explicit_theme,
                color: launch.color,
            },
        ));
        app.finish();
        app.cleanup();
        app.update();
        let focus_follows_mouse = app
            .world_mut()
            .query_filtered::<&TuiDisplay, With<PrimaryWindow>>()
            .iter(app.world())
            .next()
            .is_some_and(|d| d.focus_follows_mouse);
        let profile = app
            .world_mut()
            .query::<&TtySessionProfile>()
            .iter(app.world())
            .next()
            .cloned()
            .unwrap_or_default();
        let modes = TtyTerminalModes::from((&profile, focus_follows_mouse));
        let driver = match TerminalDriver::try_from(modes) {
            Ok(driver) => driver,
            Err(error) => return CliOutcome(Err(error.to_string())),
        };
        app.world_mut().spawn((Name::new("TerminalDriver"), driver));
        loop {
            app.update();
            let outcome = app
                .world_mut()
                .query_filtered::<&mut TuiDisplay, With<PrimaryWindow>>()
                .iter_mut(app.world_mut())
                .next()
                .and_then(|mut display| display.exit.take())
                .or_else(|| {
                    app.should_exit().map(|exit| match exit {
                        AppExit::Success => Ok(()),
                        AppExit::Error(code) => Err(format!("TUI exited with status {code}")),
                    })
                });
            if let Some(outcome) = outcome {
                let save_path = app
                    .world_mut()
                    .query_filtered::<&FilePath, With<AutoSave<WorkspaceStore>>>()
                    .iter(app.world())
                    .next()
                    .map(|p| p.0.clone());
                let has_space = app
                    .world_mut()
                    .query_filtered::<Entity, With<Space>>()
                    .iter(app.world())
                    .next()
                    .is_some();
                if has_space && let Some(path) = save_path {
                    app.world_mut().write_message(WorkspaceSaveRequest { path });
                    app.update();
                }
                app.world_mut().write_message(TuiDetachRequest);
                app.update();
                drop(app);
                return Self(outcome.map(|()| 0));
            }
        }
    }
}

use std::env;
use std::path::PathBuf;

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use vmux_ecs::cli::{CliInvocation, CliInvocationOps, CliResult};
use vmux_ecs::profile::{Profile, ProfilePaths};
use vmux_ecs::store::{AutoSave, StorePath, WorkspaceSaveRequest, WorkspaceStore};
use vmux_layout::space::Space;

use crate::driver::io::TuiFs;
use crate::driver::page_host::TuiPageHostRunner;
use crate::driver::service::ServiceDriver;
use crate::driver::terminal::{TerminalDriver, TerminalIo};
use crate::session::{TuiDisplay, TuiSessionPlugin};
use crate::theme::{Theme, ThemePreset, ThemeStore};
use crate::world::{DesktopConfig, TuiRuntimePlugin};

pub struct TuiPlugin;

impl Plugin for TuiPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, handle);
    }
}

fn handle(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut commands: Commands,
) {
    for (entity, invocation) in &invocations {
        let result = match invocation.command.as_str() {
            "dx.tui" => TuiCliInvocation(invocation).execute(),
            "dx.tui.git" => TuiPageHostRunner::run_git(invocation),
            "dx.start" | "dx.tui.start" => TuiPageHostRunner::run_start(invocation),
            "dx.tui.open" => TuiPageHostRunner::run_open(invocation),
            _ => continue,
        };
        commands.entity(entity).insert(result);
    }
}

#[derive(Clone, Copy)]
struct TuiCliInvocation<'a>(&'a CliInvocation);

impl TuiCliInvocation<'_> {
    fn execute(self) -> CliResult {
        let invocation = self.0;
        let cwd = match CliInvocationOps(invocation).value_os("root") {
            Some(path) => PathBuf::from(path),
            None => match env::current_dir() {
                Ok(path) => path,
                Err(error) => return CliResult(Err(error.to_string())),
            },
        };
        let profile = CliInvocationOps(invocation)
            .value("profile")
            .map(Profile::named)
            .unwrap_or_else(Profile::current);
        let config = DesktopConfig::load_for_profile(&cwd, profile);
        let saved_theme = ThemeStore::load_explicit();
        let mut explicit_theme = saved_theme.is_some();
        let mut theme = saved_theme.unwrap_or_default();
        let color = TerminalIo::supports_color();
        if CliInvocationOps(invocation).flag("list-themes") {
            let output = Theme::new(theme, color).theme_list(theme);
            TerminalIo::write_stdout(&output);
            return CliResult::default();
        }
        if let Some(name) = CliInvocationOps(invocation).value("theme") {
            let Some(preset) = ThemePreset::parse(name) else {
                return CliResult(Err(format!("Unknown TUI theme: {name}")));
            };
            if let Err(error) = ThemeStore::save(preset) {
                return CliResult(Err(format!("Failed to save TUI theme: {error}")));
            }
            theme = preset;
            explicit_theme = true;
            if !TerminalIo::is_tty() {
                TerminalIo::write_stdout(&format!("CLI TUI theme set to {}\n", preset.id()));
                return CliResult::default();
            }
        }
        if !TerminalIo::is_tty() {
            return CliResult(Err(
                "Interactive TUI requires a terminal (TTY); run explicit subcommands like vmux desktop, vmux build, or vmux cache status".into(),
            ));
        }
        if env::var_os("VMUX_PROCESS_ID").is_some()
            && !CliInvocationOps(invocation).flag("inline")
            && ServiceDriver::request_open_tui_window(&cwd, explicit_theme.then_some(theme)).is_ok()
        {
            return CliResult::default();
        }
        match (TuiSessionLaunch {
            theme,
            explicit_theme,
            color,
        })
        .run(config)
        {
            Ok(()) => CliResult::default(),
            Err(error) => CliResult(Err(error)),
        }
    }
}

#[derive(Clone, Copy)]
struct TuiSessionLaunch {
    theme: ThemePreset,
    explicit_theme: bool,
    color: bool,
}

impl TuiSessionLaunch {
    fn run(self, config: DesktopConfig) -> Result<(), String> {
        let Self {
            theme,
            explicit_theme,
            color,
        } = self;
        let (cols, rows) = TerminalIo::size();
        let store_dir = ProfilePaths::for_profile(config.profile.clone())
            .profile()
            .join("tui");
        TuiFs::ensure_dir(&store_dir);
        let bar_position = ThemeStore::load_bar_position();
        let sidebar_width = ThemeStore::load_sidebar_width();
        let mut app = App::new();
        app.add_plugins((
            TuiRuntimePlugin {
                cols,
                rows,
                store_root: store_dir.clone(),
                config,
                prefer_daemon: true,
            },
            TuiSessionPlugin {
                cols,
                rows,
                bar_position,
                sidebar_width,
                theme,
                explicit_theme,
                color,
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
        let driver =
            TerminalDriver::enter(focus_follows_mouse).map_err(|error| error.to_string())?;
        app.insert_resource(driver);
        loop {
            app.update();
            let outcome = app
                .world_mut()
                .query_filtered::<&mut TuiDisplay, With<PrimaryWindow>>()
                .iter_mut(app.world_mut())
                .next()
                .and_then(|mut display| display.exit.take());
            if let Some(outcome) = outcome {
                let save_path = app
                    .world_mut()
                    .query_filtered::<&StorePath, With<AutoSave<WorkspaceStore>>>()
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
                drop(app);
                return outcome;
            }
        }
    }
}

use std::path::PathBuf;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::CliOutcome;
use vmux_ecs::time::Clock;

use crate::Artifact;
use crate::tui_render::{ErrorHint, PromptRenderer, SummaryRenderer, TerminalMode};

use super::progress_feed::ProgressFeed;
use super::{FailedDiagnostic, Hud, HudSession, PresentSet, ResultPresented, TerminalIo};

pub(super) struct HudResultsPlugin;

impl bevy_app::Plugin for HudResultsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, present.in_set(PresentSet::Results));
    }
}

fn present(
    mut results: Query<
        (
            Entity,
            &mut CliOutcome,
            Option<&HudSession>,
            Option<&FailedDiagnostic>,
            Option<&Children>,
        ),
        (Added<CliOutcome>, Without<ResultPresented>),
    >,
    artifacts: Query<&Artifact, With<vmux_ecs::Ready>>,
    mode: Single<&TerminalMode>,
    mut hud: Single<&mut Hud>,
    mut output: TerminalIo,
    mut commands: Commands,
) {
    for (entity, mut result, hud_session, diagnostic, children) in &mut results {
        let failure_tail = ProgressFeed::global().take_failure_tail();
        ProgressFeed::global().set_quiet(false);
        ProgressFeed::global().clear();
        if hud.live_session_active {
            output.deactivate();
            (hud.live_session_active, hud.expanded) = (false, false);
        }
        output.stop_ticker();
        output.clear_transient();
        commands.entity(entity).insert(ResultPresented);
        if !failure_tail.is_empty() {
            output.write_stderr(&format!("{}\n", failure_tail.join("\n")));
        }
        let ready_artifacts: Vec<PathBuf> = children
            .into_iter()
            .flat_map(|list| list.iter())
            .filter_map(|child| artifacts.get(child).ok().map(|a| a.0.clone()))
            .collect();
        if !mode.interactive || hud_session.is_some_and(|s| s.silent) {
            if let Some(line) = hud_session.and_then(|s| s.pending_check_storage.as_deref()) {
                output.write_stdout(line);
            }
            if matches!(&result.0, Ok(0)) {
                for path in &ready_artifacts {
                    let line = format!("Ready artifact: {}\n", path.display());
                    output.write_stdout(&line);
                }
            } else if let (Ok(_), Some(d)) = (&result.0, diagnostic) {
                output.write_stderr(&format!("vmux: {}\n", d.0));
            }
            continue;
        }
        match &result.0 {
            Ok(0) => {
                if let Some(s) = hud_session.filter(|s| s.header_shown) {
                    let artifact = ready_artifacts
                        .last()
                        .or(s.artifact.as_ref())
                        .map(PathBuf::as_path);
                    let cmd = if s.command == "cache clean" && !s.clean_applied {
                        "cache clean preview"
                    } else {
                        s.command.as_str()
                    };
                    let card = SummaryRenderer(**mode).summary_card(
                        cmd,
                        (s.branch.as_deref(), s.commit.as_deref()),
                        s.profile.as_deref(),
                        artifact,
                        s.free_bytes,
                        Clock::real().elapsed_since(s.started),
                    );
                    output.write_stderr(&card);
                }
            }
            Ok(_) => {
                if let Some(d) = diagnostic {
                    let card = PromptRenderer(**mode).error_card(&d.0, ErrorHint(&d.0).suggest());
                    output.write_stderr(&card);
                }
            }
            Err(error) => {
                let card = PromptRenderer(**mode).error_card(error, ErrorHint(error).suggest());
                output.write_stderr(&card);
                result.0 = Ok(1);
            }
        }
    }
}

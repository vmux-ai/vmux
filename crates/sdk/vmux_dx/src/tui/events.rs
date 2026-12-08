use bevy_app::{App, Update};
use bevy_ecs::prelude::*;

use crate::driver::tui::LiveProgress;
use crate::policy::GIB;
use crate::tui_render::TerminalMode;

use super::{
    ArtifactObserved, Hud, HudSession, Notice, NoticeTone, PresentSet, StoragePhase,
    StorageReported,
};

pub(super) struct HudEventsPlugin;

impl bevy_app::Plugin for HudEventsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (observe_artifacts, present_storage, present_notices)
                .chain()
                .in_set(PresentSet::Events),
        );
    }
}

fn observe_artifacts(
    mut events: MessageReader<ArtifactObserved>,
    mut sessions: Query<&mut HudSession>,
) {
    for event in events.read() {
        if let Ok(mut session) = sessions.get_mut(event.root) {
            session.artifact = Some(event.path.clone());
            if event.commit.is_some() {
                session.commit = event.commit.clone();
            }
        }
    }
}

fn present_storage(
    mut reports: MessageReader<StorageReported>,
    mut sessions: Query<&mut HudSession>,
    preflight_steps: Query<&ChildOf, With<crate::steps::StoragePreflightStep>>,
    mode: Res<TerminalMode>,
    mut hud: ResMut<Hud>,
) {
    for report in reports.read() {
        let free_label = format!("{:.1} GiB free", report.free_bytes as f64 / GIB as f64);
        let has_preflight = preflight_steps
            .iter()
            .any(|parent| parent.parent() == report.root);
        let mut defer_check = false;
        let mut duplicate = false;
        let mut silent = false;
        if let Ok(mut session) = sessions.get_mut(report.root) {
            session.free_bytes = Some(report.free_bytes);
            silent = session.silent;
            match report.phase {
                StoragePhase::Check => {
                    if has_preflight {
                        session.pending_check_storage =
                            Some(format!("Build storage: {free_label}\n"));
                        defer_check = true;
                    } else {
                        duplicate = session.preflight_storage_reported;
                        session.preflight_storage_reported = true;
                    }
                }
                StoragePhase::Preflight => {
                    session.pending_check_storage = None;
                    duplicate = session.preflight_storage_reported;
                    session.preflight_storage_reported = true;
                }
                StoragePhase::CleanApplied => {
                    session.clean_applied = true;
                }
                _ => {}
            }
            session.last_step_detail = Some(match report.cache_bytes {
                Some(cache) => format!("{free_label}, {:.1} GiB caches", cache as f64 / GIB as f64),
                None => free_label.clone(),
            });
        }
        if mode.interactive && !silent {
            if let Some(warning) = &report.warning {
                LiveProgress::push_recent_log(&format!("! {warning}"));
            }
            if matches!(
                report.phase,
                StoragePhase::Report | StoragePhase::CleanPreview | StoragePhase::CleanApplied
            ) && let Some(cache) = report.cache_bytes
            {
                let theme = crate::tui_render::TerminalModeOps(*mode).theme();
                let gauge = crate::tui_render::BarRenderer(*mode).storage_gauge(
                    report.free_bytes,
                    cache,
                    16,
                );
                let text = format!(
                    "  {gauge}  {} free · {} compile caches\n",
                    theme.green(&format!("{:.1} GiB", report.free_bytes as f64 / GIB as f64)),
                    theme.gold(&format!("{:.1} GiB", cache as f64 / GIB as f64)),
                );
                crate::driver::tui::LiveWriterMut(&mut hud.writer).write_block(&text);
            }
            continue;
        }
        match report.phase {
            StoragePhase::Check => {
                if !defer_check && !duplicate {
                    crate::driver::tui::LiveWriterMut(&mut hud.writer)
                        .write_stdout(&format!("Build storage: {free_label}\n"));
                }
            }
            StoragePhase::Preflight => {
                if !duplicate {
                    crate::driver::tui::LiveWriterMut(&mut hud.writer)
                        .write_stdout(&format!("Build storage: {free_label}\n"));
                }
            }
            StoragePhase::Finish => {
                let profile = report.profile.as_deref().unwrap_or("dev");
                crate::driver::tui::LiveWriterMut(&mut hud.writer).write_stdout(&format!(
                    "Build storage: {free_label} after {profile} build\n"
                ));
            }
            StoragePhase::Report | StoragePhase::CleanPreview | StoragePhase::CleanApplied => {
                let cache = report.cache_bytes.unwrap_or(0) as f64 / GIB as f64;
                crate::driver::tui::LiveWriterMut(&mut hud.writer).write_stdout(&format!(
                    "Build storage: {free_label}, {cache:.1} GiB of compile caches\n"
                ));
            }
        }
        if let Some(warning) = &report.warning {
            crate::driver::tui::LiveWriterMut(&mut hud.writer)
                .write_stderr(&format!("{warning}\n"));
        }
    }
}

fn present_notices(
    mut notices: MessageReader<Notice>,
    sessions: Query<&HudSession>,
    mode: Res<TerminalMode>,
    mut hud: ResMut<Hud>,
) {
    for notice in notices.read() {
        let silent = notice
            .root
            .and_then(|root| sessions.get(root).ok())
            .is_some_and(|session| session.silent);
        if mode.interactive && !silent {
            LiveProgress::push_recent_log(&notice.text);
            continue;
        }
        match notice.tone {
            NoticeTone::Stdout => {
                crate::driver::tui::LiveWriterMut(&mut hud.writer)
                    .write_stdout(&format!("{}\n", notice.text));
            }
            NoticeTone::Info | NoticeTone::Warning => {
                crate::driver::tui::LiveWriterMut(&mut hud.writer)
                    .write_stderr(&format!("{}\n", notice.text));
            }
        }
    }
}

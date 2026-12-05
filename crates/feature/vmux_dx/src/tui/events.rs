use bevy_app::{App, Update};
use bevy_ecs::prelude::*;

use crate::driver::tui::LiveProgress;
use crate::policy::GIB;
use crate::tui_render::{NoticeStyle, TerminalMode};

use super::{
    ArtifactObserved, BuilderActive, Hud, HudSession, Notice, NoticeTone, PresentSet, StoragePhase,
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
    mut sessions: Query<(&mut HudSession, Has<BuilderActive>)>,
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
        let mut builder_active = false;
        if let Ok((mut session, is_builder)) = sessions.get_mut(report.root) {
            builder_active = is_builder;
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
        if builder_active {
            if let Some(warning) = &report.warning {
                LiveProgress::push_log(&format!("warning: {warning}"));
            }
            continue;
        }
        if mode.interactive && !silent {
            if let Some(warning) = &report.warning {
                let line = mode.notice_line(NoticeStyle::Warning, warning);
                hud.writer.write_block(&line);
            }
            if matches!(
                report.phase,
                StoragePhase::Report | StoragePhase::CleanPreview | StoragePhase::CleanApplied
            ) && let Some(cache) = report.cache_bytes
            {
                let theme = mode.theme();
                let gauge = mode.storage_gauge(report.free_bytes, cache, 16);
                let text = format!(
                    "  {gauge}  {} free · {} compile caches\n",
                    theme.green(&format!("{:.1} GiB", report.free_bytes as f64 / GIB as f64)),
                    theme.gold(&format!("{:.1} GiB", cache as f64 / GIB as f64)),
                );
                hud.writer.write_block(&text);
            }
            continue;
        }
        match report.phase {
            StoragePhase::Check => {
                if !defer_check && !duplicate {
                    hud.writer
                        .write_stdout(&format!("Build storage: {free_label}\n"));
                }
            }
            StoragePhase::Preflight => {
                if !duplicate {
                    hud.writer
                        .write_stdout(&format!("Build storage: {free_label}\n"));
                }
            }
            StoragePhase::Finish => {
                let profile = report.profile.as_deref().unwrap_or("dev");
                hud.writer.write_stdout(&format!(
                    "Build storage: {free_label} after {profile} build\n"
                ));
            }
            StoragePhase::Report | StoragePhase::CleanPreview | StoragePhase::CleanApplied => {
                let cache = report.cache_bytes.unwrap_or(0) as f64 / GIB as f64;
                hud.writer.write_stdout(&format!(
                    "Build storage: {free_label}, {cache:.1} GiB of compile caches\n"
                ));
            }
        }
        if let Some(warning) = &report.warning {
            hud.writer.write_stderr(&format!("{warning}\n"));
        }
    }
}

fn present_notices(
    mut notices: MessageReader<Notice>,
    sessions: Query<(&HudSession, Has<BuilderActive>)>,
    builders: Query<(), With<BuilderActive>>,
    mode: Res<TerminalMode>,
    mut hud: ResMut<Hud>,
) {
    let any_builder = !builders.is_empty();
    for notice in notices.read() {
        let (silent, builder_active) = notice
            .root
            .and_then(|root| sessions.get(root).ok())
            .map(|(session, is_builder)| (session.silent, is_builder))
            .unwrap_or((false, any_builder));
        if builder_active || LiveProgress::is_builder_tui() {
            LiveProgress::push_log(&notice.text);
            continue;
        }
        if mode.interactive && !silent {
            let style = match notice.tone {
                NoticeTone::Info => NoticeStyle::Info,
                NoticeTone::Warning => NoticeStyle::Warning,
                NoticeTone::Stdout => NoticeStyle::Detail,
            };
            let line = mode.notice_line(style, &notice.text);
            hud.writer.write_block(&line);
            continue;
        }
        match notice.tone {
            NoticeTone::Stdout => {
                hud.writer.write_stdout(&format!("{}\n", notice.text));
            }
            NoticeTone::Info | NoticeTone::Warning => {
                hud.writer.write_stderr(&format!("{}\n", notice.text));
            }
        }
    }
}

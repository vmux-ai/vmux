use std::collections::BTreeMap;
use std::path::PathBuf;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{Cwd, JobWake};

use crate::Completion;
use crate::execution::Failure;
use crate::policy::GIB;

use super::{
    Capacity, Complete, DecideSet, Failed, Phase, Queued, ReleaseSet, RequestKind, Root, Sent,
    Usage,
};

pub(super) struct StorageCompletionPlugin;

impl bevy_app::Plugin for StorageCompletionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, report.in_set(DecideSet::Report))
            .add_systems(Update, finish.in_set(ReleaseSet::Finish));
    }
}

#[derive(SystemParam)]
struct ReportData<'w, 's> {
    capacities: Query<'w, 's, &'static Capacity>,
    usages: Query<'w, 's, &'static Usage>,
    dep_files:
        Query<'w, 's, (&'static Root, &'static ChildOf), (With<super::DepFile>, With<Queued>)>,
    paths: Query<'w, 's, &'static Cwd>,
    queued: Query<'w, 's, (&'static Root, &'static Cwd), With<Queued>>,
}

impl ReportData<'_, '_> {
    fn dep_notices(&self, entity: Entity, apply: bool) -> Vec<String> {
        let mut deps = BTreeMap::<&std::path::Path, usize>::new();
        for (root, parent) in &self.dep_files {
            if root.0 == entity
                && let Ok(directory) = self.paths.get(parent.parent())
            {
                *deps.entry(directory.0.as_path()).or_insert(0) += 1;
            }
        }
        let mut out = Vec::new();
        for (directory, count) in deps {
            let line = if apply {
                format!(
                    "Build storage: removed {count} cached files from {}",
                    directory.display()
                )
            } else {
                format!(
                    "Build storage: would remove {count} cached files in {}",
                    directory.display()
                )
            };
            out.push(line);
        }
        out
    }

    fn queued_paths(&self, entity: Entity) -> Vec<PathBuf> {
        self.queued
            .iter()
            .filter(|(root, _)| root.0 == entity)
            .map(|(_, path)| path.0.clone())
            .collect()
    }
}

fn report(
    requests: Query<
        (Entity, &super::Request, &super::Captured, &Phase),
        (Without<Complete>, Without<Failed>),
    >,
    facts: Query<super::queries::FactRow>,
    data: ReportData,
    mut commands: Commands,
) {
    for (entity, request, captured, phase) in &requests {
        if *phase != Phase::Reporting {
            continue;
        }
        let Ok((_, _, storage, _)) = facts.get(captured.root) else {
            continue;
        };
        let Ok(capacity) = data.capacities.get(entity) else {
            continue;
        };
        let apply =
            matches!(request.kind, RequestKind::Preflight | RequestKind::Finish) || request.apply;
        for text in data.dep_notices(entity, apply) {
            commands.write_message(crate::tui::Notice {
                root: Some(captured.root),
                tone: crate::tui::NoticeTone::Stdout,
                text,
            });
        }
        let policy = &storage.policy;
        match request.kind {
            RequestKind::Preflight => {
                if capacity.0 < policy.minimum {
                    commands.write_message(crate::tui::StorageReported {
                        root: captured.root,
                        free_bytes: capacity.0,
                        cache_bytes: None,
                        warning: None,
                        phase: crate::tui::StoragePhase::Preflight,
                        profile: None,
                    });
                    commands.entity(entity).insert(Failed(Failure::message(format!(
                        "Insufficient build space: need {} GiB free; stop unused apps/builds and run vmux cache clean --apply",
                        policy.minimum as f64 / GIB as f64
                    ))));
                    continue;
                }
                let warning = (capacity.0 < policy.warning).then(|| {
                    format!(
                        "Build storage: warning, less than {} GiB free",
                        policy.warning as f64 / GIB as f64
                    )
                });
                commands.write_message(crate::tui::StorageReported {
                    root: captured.root,
                    free_bytes: capacity.0,
                    cache_bytes: None,
                    warning,
                    phase: crate::tui::StoragePhase::Preflight,
                    profile: None,
                });
            }
            RequestKind::Finish => {
                let profile = request.profile.clone();
                let warning = (capacity.0 < policy.warning).then(|| {
                    "Build storage: free space remains low; active profiles and distribution artifacts were kept".into()
                });
                commands.write_message(crate::tui::StorageReported {
                    root: captured.root,
                    free_bytes: capacity.0,
                    cache_bytes: None,
                    warning,
                    phase: crate::tui::StoragePhase::Finish,
                    profile,
                });
            }
            RequestKind::Clean | RequestKind::Report => {
                let Ok(usage) = data.usages.get(entity) else {
                    continue;
                };
                let phase = match request.kind {
                    RequestKind::Report => crate::tui::StoragePhase::Report,
                    RequestKind::Clean if request.apply => crate::tui::StoragePhase::CleanApplied,
                    _ => crate::tui::StoragePhase::CleanPreview,
                };
                commands.write_message(crate::tui::StorageReported {
                    root: captured.root,
                    free_bytes: capacity.0,
                    cache_bytes: Some(usage.0),
                    warning: None,
                    phase,
                    profile: None,
                });
                if matches!(request.kind, RequestKind::Clean) && !request.apply {
                    let targets = data.queued_paths(entity);
                    commands.write_message(crate::tui::CleanPreviewed {
                        root: captured.root,
                        reclaimable_count: targets.len(),
                        free_bytes: capacity.0,
                        cache_bytes: usage.0,
                        targets,
                    });
                }
            }
            _ => {}
        }
        commands.entity(entity).insert(Complete);
    }
}

fn finish(
    requests: Query<
        (
            Entity,
            &super::Request,
            &super::Captured,
            Option<&ChildOf>,
            Option<&Failed>,
            Option<&Complete>,
        ),
        Without<Sent>,
    >,
    rows: Query<&Root>,
    mut completions: MessageWriter<Completion>,
    mut notices: MessageWriter<crate::tui::Notice>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, request, captured, _parent, failed, complete) in &requests {
        if failed.is_none() && complete.is_none() || rows.iter().any(|root| root.0 == entity) {
            continue;
        }
        let result = match failed {
            Some(failed)
                if matches!(request.kind, RequestKind::Finish)
                    && crate::platform::SignalPending::from(()).0.is_none() =>
            {
                notices.write(crate::tui::Notice {
                    root: Some(captured.root),
                    tone: crate::tui::NoticeTone::Warning,
                    text: format!(
                        "Build storage: cleanup skipped after successful build: {}",
                        failed.0
                    ),
                });
                Ok(())
            }
            Some(failed) => Err(failed.0.clone()),
            None => Ok(()),
        };
        completions.write(Completion {
            entity,
            context: captured.root,
            attempt: captured.attempt,
            result,
        });
        commands.entity(entity).insert(Sent);
        wake.0.wake_by_ref();
    }
}

use super::super::ActiveRoot;
use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use serde_json::Value;
use vmux_ecs::Order;

use super::super::{
    Completed, Context, IoEmit, IoRequest, LatestRead, ReadFilter, ReadRow, Sequence,
};
use super::{CheckStep, Checks, Evidence, Phase, Profile, ProfileOwner};
use crate::Settings;
use crate::ci::runtime::io::fs::{Print, Written};
use crate::ci::runtime::io::process::{ProbeCapture, ProbedCapture, ProbedText};

pub(super) struct ReusePlugin;

impl bevy_app::Plugin for ReusePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (jobs, artifacts, emit, printed)
                .chain()
                .in_set(CheckStep::Reuse),
        );
    }
}

#[derive(bevy_ecs::system::SystemParam)]
struct Results<'w, 's> {
    print_slot_written: Query<'w, 's, ReadRow<Written>, ReadFilter<PrintSlot>>,
    jobs_slot_probed_capture: Query<'w, 's, ReadRow<ProbedCapture>, ReadFilter<JobsSlot>>,
    artifacts_slot_probed_capture: Query<'w, 's, ReadRow<ProbedCapture>, ReadFilter<ArtifactsSlot>>,
}

#[derive(Component)]
pub(super) struct JobsSlot;

#[derive(Component)]
struct ArtifactsSlot;

#[derive(Component)]
struct PrintSlot;

#[derive(Component)]
struct MatchedJob {
    attempt: u64,
}
fn jobs(
    mut roots: Query<
        '_,
        '_,
        (
            Entity,
            &'static mut Checks,
            &'static Context,
            &'static Settings,
            &'static mut Phase,
            &'static mut Sequence,
        ),
        ActiveRoot,
    >,
    mut profiles: Query<
        '_,
        '_,
        (
            Entity,
            &'static Profile,
            &'static ProfileOwner,
            &'static mut Evidence,
        ),
        Without<crate::ci::runtime::io::Owner>,
    >,
    mut commands: Commands,
    results: Results,
) {
    for (entity, mut checks, context, settings, mut phase, mut sequence) in &mut roots {
        if *phase != Phase::Jobs {
            continue;
        }
        let Some(result) = LatestRead::from((&results.jobs_slot_probed_capture, entity))
            .0
            .map(|c| ProbedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let parsed = result
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(text).ok());
        let jobs = parsed
            .as_ref()
            .filter(|value| value["total_count"].as_u64().unwrap_or(101) <= 100)
            .and_then(|value| value["jobs"].as_array())
            .filter(|jobs| jobs.len() <= 100);
        let Some(jobs) = jobs else {
            for (_, _, owner, mut evidence) in &mut profiles {
                if owner.0 == entity {
                    evidence.reuse.clear();
                }
            }
            *phase = Phase::Emit;
            continue;
        };
        let mut matched = false;
        for (profile_entity, profile, owner, mut evidence) in &mut profiles {
            if owner.0 != entity || evidence.settled || evidence.claim.is_empty() {
                continue;
            }
            let entries: Vec<_> = jobs
                .iter()
                .filter(|job| job["name"].as_str() == Some(&profile.name))
                .collect();
            if entries.is_empty() {
                continue;
            }
            if entries.len() != 1 {
                evidence.settled = true;
                continue;
            }
            let job = entries[0];
            if job["conclusion"].as_str() == Some("skipped") {
                continue;
            }
            if job["status"].as_str() != Some("completed")
                || job["conclusion"].as_str() != Some("success")
            {
                evidence.settled = true;
                continue;
            }
            let attempt = job["run_attempt"].as_u64().or(checks.attempt).unwrap_or(0);
            if attempt == 0 || Some(attempt) != checks.attempt {
                evidence.settled = true;
                continue;
            }
            commands
                .entity(profile_entity)
                .insert(MatchedJob { attempt });
            matched = true;
        }
        if matched && let Some(current) = checks.current {
            let endpoint = format!(
                "repos/{}/actions/runs/{current}/artifacts?per_page=100",
                checks.repository
            );
            commands.spawn(IoRequest::from((
                entity,
                &mut *sequence,
                ProbeCapture::from(crate::ci::runtime::io::process::Capture::process(
                    &context.root,
                    &settings.0,
                    "gh",
                    &["api", &endpoint],
                )),
                ArtifactsSlot,
            )));
            *phase = Phase::Artifacts;
        } else {
            checks.cursor += 1;
            *phase = Phase::Candidate;
        }
    }
}
fn artifacts(
    mut roots: Query<'_, '_, (Entity, &'static mut Checks, &'static mut Phase), ActiveRoot>,
    mut profiles: Query<
        '_,
        '_,
        (
            Entity,
            &'static ProfileOwner,
            &'static mut Evidence,
            Option<&'static MatchedJob>,
        ),
        Without<crate::ci::runtime::io::Owner>,
    >,
    mut commands: Commands,
    results: Results,
) {
    for (entity, mut checks, mut phase) in &mut roots {
        if *phase != Phase::Artifacts {
            continue;
        }
        let Some(result) = LatestRead::from((&results.artifacts_slot_probed_capture, entity))
            .0
            .map(|c| ProbedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let value: Value = match result
            .and_then(|text| serde_json::from_str(text).map_err(|error| error.to_string()))
        {
            Ok(value) => value,
            Err(_) => {
                for (_, owner, mut evidence, _) in &mut profiles {
                    if owner.0 == entity {
                        evidence.reuse.clear();
                    }
                }
                *phase = Phase::Emit;
                continue;
            }
        };
        let Some(artifacts) = value["artifacts"].as_array() else {
            for (_, owner, mut evidence, _) in &mut profiles {
                if owner.0 == entity {
                    evidence.reuse.clear();
                }
            }
            *phase = Phase::Emit;
            continue;
        };
        if artifacts.len() > 100 || value["total_count"].as_u64().unwrap_or(101) > 100 {
            for (_, owner, mut evidence, _) in &mut profiles {
                if owner.0 == entity {
                    evidence.reuse.clear();
                }
            }
            *phase = Phase::Emit;
            continue;
        }
        for (profile_entity, owner, mut evidence, matched) in &mut profiles {
            if owner.0 != entity {
                continue;
            }
            let Some(matched) = matched else {
                continue;
            };
            let name = format!("{}-{}", evidence.claim, matched.attempt);
            if let Some(current) = checks.current
                && artifacts.iter().any(|artifact| {
                    artifact["expired"].as_bool() == Some(false)
                        && artifact["name"].as_str() == Some(&name)
                })
            {
                evidence.reuse = current.to_string();
                evidence.settled = true;
            }
            commands.entity(profile_entity).remove::<MatchedJob>();
        }
        checks.cursor += 1;
        *phase = Phase::Candidate;
    }
}
fn emit(
    mut roots: Query<
        '_,
        '_,
        (Entity, &'static mut Phase, &'static mut Sequence),
        (ActiveRoot, With<Checks>),
    >,
    profiles: Query<
        '_,
        '_,
        (
            &'static Profile,
            &'static ProfileOwner,
            &'static Evidence,
            &'static Order,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, mut phase, mut sequence) in &mut roots {
        if *phase != Phase::Emit {
            continue;
        }
        let mut values: Vec<_> = profiles
            .iter()
            .filter(|(_, owner, _, _)| owner.0 == entity)
            .collect();
        values.sort_by_key(|(_, _, _, order)| order.0);
        let mut output = String::new();
        let matrix = super::Matrix::from(values.as_slice());
        for (profile, _, evidence, _) in values {
            let key = profile.key.replace('-', "_");
            output.push_str(&format!(
                "check_{key}={}\nreuse_{key}={}\n",
                evidence.claim, evidence.reuse
            ));
        }
        let encoded_matrix = match serde_json::to_string(&matrix) {
            Ok(encoded) => encoded,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Completed::from(error.to_string()));
                continue;
            }
        };
        output.push_str(&format!(
            "tests={encoded_matrix}\ntest_count={}\n",
            matrix.include.len()
        ));
        commands.spawn(IoEmit::from((
            entity,
            &mut *sequence,
            Print(output.into_bytes()),
            PrintSlot,
        )));
        *phase = Phase::Printed;
    }
}
fn printed(
    roots: Query<'_, '_, (Entity, &'static Phase), ActiveRoot>,
    mut commands: Commands,
    results: Results,
) {
    for (entity, phase) in &roots {
        if *phase == Phase::Printed
            && LatestRead::from((&results.print_slot_written, entity))
                .0
                .is_some()
        {
            commands.entity(entity).insert(Completed(Ok(0)));
        }
    }
}

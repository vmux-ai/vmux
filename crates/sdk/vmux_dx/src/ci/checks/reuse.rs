use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use serde_json::Value;
use vmux_ecs::Order;

use super::super::{Completed, Context, Io, Reads, Root, Sequence};
use super::{CheckStep, Checks, Evidence, Phase, Profile, ProfileOwner};
use crate::Settings;
use crate::driver::ci::fs::{Print, Written};
use crate::driver::ci::process::{ProbeCapture, ProbedCapture};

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
    print_slot_written: Reads<'w, 's, Written, PrintSlot>,
    jobs_slot_probed_capture: Reads<'w, 's, ProbedCapture, JobsSlot>,
    artifacts_slot_probed_capture: Reads<'w, 's, ProbedCapture, ArtifactsSlot>,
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
    mut roots: JobsRoots<'_, '_>,
    mut profiles: JobsProfiles<'_, '_>,
    mut io: Io,
    results: Results,
) {
    for (entity, mut checks, context, settings, mut phase, mut sequence) in &mut roots {
        if *phase != Phase::Jobs {
            continue;
        }
        let Some(result) = results
            .jobs_slot_probed_capture
            .get(entity)
            .map(|c| crate::driver::ci::process::ProbedText(c).text())
        else {
            continue;
        };
        let value: Value = match result
            .and_then(|text| serde_json::from_str(text).map_err(|error| error.to_string()))
        {
            Ok(value) => value,
            Err(_) => {
                for (_, _, owner, mut evidence) in &mut profiles {
                    if owner.0 == entity {
                        evidence.reuse.clear();
                    }
                }
                *phase = Phase::Emit;
                continue;
            }
        };
        let Some(jobs) = value["jobs"].as_array() else {
            for (_, _, owner, mut evidence) in &mut profiles {
                if owner.0 == entity {
                    evidence.reuse.clear();
                }
            }
            *phase = Phase::Emit;
            continue;
        };
        if jobs.len() > 100 || value["total_count"].as_u64().unwrap_or(101) > 100 {
            for (_, _, owner, mut evidence) in &mut profiles {
                if owner.0 == entity {
                    evidence.reuse.clear();
                }
            }
            *phase = Phase::Emit;
            continue;
        }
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
            io.commands
                .entity(profile_entity)
                .insert(MatchedJob { attempt });
            matched = true;
        }
        if matched {
            let endpoint = format!(
                "repos/{}/actions/runs/{}/artifacts?per_page=100",
                checks.repository,
                checks.current.unwrap()
            );
            io.request(
                entity,
                &mut sequence,
                ProbeCapture(crate::ci::ContextOps(context).process(
                    &settings.0,
                    "gh",
                    &["api", &endpoint],
                )),
                ArtifactsSlot,
            );
            *phase = Phase::Artifacts;
        } else {
            checks.cursor += 1;
            *phase = Phase::Candidate;
        }
    }
}
fn artifacts(
    mut roots: ArtifactsRoots<'_, '_>,
    mut profiles: ArtifactsProfiles<'_, '_>,
    mut io: Io,
    results: Results,
) {
    for (entity, mut checks, mut phase) in &mut roots {
        if *phase != Phase::Artifacts {
            continue;
        }
        let Some(result) = results
            .artifacts_slot_probed_capture
            .get(entity)
            .map(|c| crate::driver::ci::process::ProbedText(c).text())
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
            if artifacts.iter().any(|artifact| {
                artifact["expired"].as_bool() == Some(false)
                    && artifact["name"].as_str() == Some(&name)
            }) {
                evidence.reuse = checks.current.unwrap().to_string();
                evidence.settled = true;
            }
            io.commands.entity(profile_entity).remove::<MatchedJob>();
        }
        checks.cursor += 1;
        *phase = Phase::Candidate;
    }
}
fn emit(mut roots: EmitRoots<'_, '_>, profiles: EmitProfiles<'_, '_>, mut io: Io) {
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
        let matrix = super::ChecksOps::matrix(&values);
        for (profile, _, evidence, _) in values {
            let key = profile.key.replace('-', "_");
            output.push_str(&format!(
                "check_{key}={}\nreuse_{key}={}\n",
                evidence.claim, evidence.reuse
            ));
        }
        output.push_str(&format!(
            "tests={}\ntest_count={}\n",
            serde_json::to_string(&matrix).unwrap(),
            matrix.include.len()
        ));
        io.emit(entity, &mut sequence, Print(output.into_bytes()), PrintSlot);
        *phase = Phase::Printed;
    }
}
fn printed(roots: PrintedRoots<'_, '_>, mut io: Io, results: Results) {
    for (entity, phase) in &roots {
        if *phase == Phase::Printed && results.print_slot_written.get(entity).is_some() {
            io.commands.entity(entity).insert(Completed(Ok(0)));
        }
    }
}

type JobsRoots<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut Checks,
        &'static Context,
        &'static Settings,
        &'static mut Phase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Completed>),
>;
type JobsProfiles<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Profile,
        &'static ProfileOwner,
        &'static mut Evidence,
    ),
    Without<crate::ci::io::Owner>,
>;
type ArtifactsRoots<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static mut Checks, &'static mut Phase),
    (With<Root>, Without<Completed>),
>;
type ArtifactsProfiles<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ProfileOwner,
        &'static mut Evidence,
        Option<&'static MatchedJob>,
    ),
    Without<crate::ci::io::Owner>,
>;
type EmitRoots<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static mut Phase, &'static mut Sequence),
    (With<Root>, With<Checks>, Without<Completed>),
>;
type EmitProfiles<'w, 's> = Query<
    'w,
    's,
    (
        &'static Profile,
        &'static ProfileOwner,
        &'static Evidence,
        &'static Order,
    ),
>;
type PrintedRoots<'w, 's> =
    Query<'w, 's, (Entity, &'static Phase), (With<Root>, Without<Completed>)>;

use super::super::{ActiveRoot, CiStepInvocation, CiStepInvocationItem};
use std::fmt::Write as _;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use globset::GlobBuilder;
use serde_json::Value;
use sha2::{Digest, Sha256};
use vmux_ecs::Order;

use super::super::{Context, IoRequest, LatestRead, ReadFilter, ReadRow, Sequence};
use super::reuse::JobsSlot;
use super::{Candidate, CandidateOwner, CheckStep, Checks, Evidence, Phase, Profile, ProfileOwner};
use crate::ci::io::process::{Captured, CapturedText, ProbeCapture, ProbedCapture, ProbedText};
use vmux_dx::Settings;

pub(super) struct DiscoveryPlugin;

impl bevy_app::Plugin for DiscoveryPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (start, fingerprint, list_runs, next_run)
                .chain()
                .in_set(CheckStep::Discover),
        );
    }
}

#[derive(Component)]
struct TreeSlot;

#[derive(Component)]
struct RunsSlot;

fn start(
    mut requests: Query<'_, '_, CiStepInvocation, (ActiveRoot, Without<Checks>)>,
    mut commands: Commands,
) {
    for CiStepInvocationItem {
        entity,
        invocation,
        context,
        settings,
        mut sequence,
    } in &mut requests
    {
        if !(invocation.command == "dx.ci.checks-plan") {
            continue;
        }
        let checks = match Checks::settings(settings) {
            Ok(value) => value,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(crate::ci::Completed::from(error));
                continue;
            }
        };
        let profiles = match super::CheckProfiles::try_from(settings) {
            Ok(value) => value.0,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(crate::ci::Completed::from(error));
                continue;
            }
        };
        for (index, profile) in profiles.into_iter().enumerate() {
            commands.spawn((
                Name::new("CI check"),
                vmux_ecs::CreatedAt::now(),
                ChildOf(entity),
                profile,
                Evidence::default(),
                ProfileOwner(entity),
                Order(index as u32),
            ));
        }
        if checks.eligible {
            commands.spawn(IoRequest::from((
                entity,
                &mut *sequence,
                crate::ci::io::process::Capture::git(
                    &context.root,
                    &settings.0,
                    &["ls-tree", "-r", "-z", &checks.tree],
                ),
                TreeSlot,
            )));
            commands.entity(entity).insert((checks, Phase::Tree));
        } else {
            commands.entity(entity).insert((checks, Phase::Emit));
        }
    }
}
fn fingerprint(
    mut roots: Query<'_, '_, (Entity, &'static Checks, &'static mut Phase), ActiveRoot>,
    mut profiles: Query<
        '_,
        '_,
        (
            &'static Profile,
            &'static ProfileOwner,
            &'static mut Evidence,
        ),
        Without<crate::ci::io::Owner>,
    >,
    mut commands: Commands,
    tree_slot_captured: Query<ReadRow<Captured>, ReadFilter<TreeSlot>>,
) {
    for (entity, checks, mut phase) in &mut roots {
        if *phase != Phase::Tree {
            continue;
        }
        let Some(result) = LatestRead::from((&tree_slot_captured, entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let text = match result {
            Ok(value) => value.to_owned(),
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(crate::ci::Completed::from(error));
                continue;
            }
        };
        for (profile, owner, mut evidence) in &mut profiles {
            if owner.0 != entity || !profile.enabled {
                continue;
            }
            let mut matchers = Vec::new();
            for pattern in &profile.paths {
                match GlobBuilder::new(pattern)
                    .literal_separator(true)
                    .backslash_escape(true)
                    .build()
                {
                    Ok(glob) => matchers.push(glob.compile_matcher()),
                    Err(error) => {
                        commands
                            .entity(entity)
                            .insert(crate::ci::Completed::from(error.to_string()));
                    }
                }
            }
            let mut hash = Sha256::new();
            hash.update(format!(
                "v2\0{}\0{}\0{}\0{}\0{}\0{}\0",
                checks.repository,
                checks.number,
                checks.base,
                profile.key,
                profile.name,
                profile.scope
            ));
            let Ok(encoded_paths) = serde_json::to_vec(&profile.paths) else {
                commands.entity(entity).insert(crate::ci::Completed::from(
                    "Failed to encode CI profile paths",
                ));
                continue;
            };
            hash.update(encoded_paths);
            let mut eligible = true;
            let mut count = 0;
            for record in text.split('\0') {
                if record.is_empty() {
                    continue;
                }
                let Some((header, path)) = record.split_once('\t') else {
                    eligible = false;
                    break;
                };
                if !matchers.iter().any(|matcher| matcher.is_match(path)) {
                    continue;
                }
                count += 1;
                let mut fields = header.split_whitespace();
                let mode = fields.next().unwrap_or("");
                let kind = fields.next().unwrap_or("");
                let sha = fields.next().unwrap_or("");
                if !matches!(mode, "100644" | "100755")
                    || kind != "blob"
                    || !super::CheckSha::from(sha).0
                {
                    eligible = false;
                }
                hash.update(format!("\0{mode}\0{path}\0{sha}"));
            }
            if eligible && count > 0 {
                evidence.claim = format!(
                    "ci-check-v2-{}-{}-{}-{:x}",
                    checks.number,
                    checks.base,
                    profile.key,
                    hash.finalize()
                );
            }
        }
        *phase = Phase::Runs;
    }
}
fn list_runs(
    mut roots: Query<
        '_,
        '_,
        (
            Entity,
            &'static Checks,
            &'static Context,
            &'static Settings,
            &'static mut Phase,
            &'static mut Sequence,
        ),
        ActiveRoot,
    >,
    mut commands: Commands,
) {
    for (entity, checks, context, settings, mut phase, mut sequence) in &mut roots {
        if *phase != Phase::Runs {
            continue;
        }
        let endpoint = format!(
            "repos/{}/actions/workflows/ci.yml/runs?event=pull_request&branch={}&per_page=20",
            checks.repository,
            String::from(UrlSegment(&checks.branch))
        );
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            ProbeCapture::from(crate::ci::io::process::Capture::process(
                &context.root,
                &settings.0,
                "gh",
                &["api", &endpoint],
            )),
            RunsSlot,
        )));
        *phase = Phase::Candidate;
    }
}
fn next_run(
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
    runs: Query<'_, '_, (&'static Candidate, &'static CandidateOwner, &'static Order)>,
    mut commands: Commands,
    runs_slot_probed_capture: Query<ReadRow<ProbedCapture>, ReadFilter<RunsSlot>>,
) {
    for (entity, mut checks, context, settings, mut phase, mut sequence) in &mut roots {
        if *phase != Phase::Candidate {
            continue;
        }
        let exists = runs.iter().any(|(_, owner, _)| owner.0 == entity);
        if !exists && checks.cursor == 0 {
            let Some(result) = LatestRead::from((&runs_slot_probed_capture, entity))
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
                    *phase = Phase::Emit;
                    continue;
                }
            };
            let Some(list) = value["workflow_runs"].as_array() else {
                *phase = Phase::Emit;
                continue;
            };
            let mut candidates = Vec::new();
            for run in list.iter().take(20) {
                let Some(id) = run["id"].as_u64() else {
                    continue;
                };
                if id == checks.run_id
                    || run["event"].as_str() != Some("pull_request")
                    || run["head_branch"].as_str() != Some(&checks.branch)
                    || run.pointer("/repository/full_name").and_then(Value::as_str)
                        != Some(&checks.repository)
                    || run
                        .pointer("/head_repository/full_name")
                        .and_then(Value::as_str)
                        != Some(&checks.repository)
                    || run["path"].as_str() != Some(".github/workflows/ci.yml")
                {
                    continue;
                }
                if let Some(attempt) = run["run_attempt"].as_u64().filter(|value| *value > 0) {
                    candidates.push((id, attempt));
                }
            }
            candidates.sort_by_key(|candidate| std::cmp::Reverse(candidate.0));
            if candidates.is_empty() {
                *phase = Phase::Emit;
                continue;
            }
            for (index, (id, attempt)) in candidates.into_iter().enumerate() {
                commands.spawn((
                    Candidate { id, attempt },
                    CandidateOwner(entity),
                    Order(index as u32),
                ));
            }
            continue;
        }
        let current = runs
            .iter()
            .find(|(_, owner, order)| owner.0 == entity && order.0 == checks.cursor);
        let Some((run, _, _)) = current else {
            *phase = Phase::Emit;
            continue;
        };
        checks.current = Some(run.id);
        checks.attempt = Some(run.attempt);
        let endpoint = format!(
            "repos/{}/actions/runs/{}/jobs?filter=latest&per_page=100",
            checks.repository, run.id
        );
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            ProbeCapture::from(crate::ci::io::process::Capture::process(
                &context.root,
                &settings.0,
                "gh",
                &["api", &endpoint],
            )),
            JobsSlot,
        )));
        *phase = Phase::Jobs;
    }
}

#[derive(Clone, Copy)]
struct UrlSegment<'a>(&'a str);

impl From<UrlSegment<'_>> for String {
    fn from(segment: UrlSegment<'_>) -> Self {
        let mut encoded = String::with_capacity(segment.0.len());
        for byte in segment.0.bytes() {
            if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
                encoded.push(byte as char);
            } else {
                let _ = write!(encoded, "%{byte:02X}");
            }
        }
        encoded
    }
}

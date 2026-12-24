use std::fmt::Write as _;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use globset::GlobBuilder;
use serde_json::Value;
use sha2::{Digest, Sha256};
use vmux_ecs::Order;
use vmux_ecs::cli::CliInvocation;

use super::super::{Completed, Context, Io, LatestRead, Reads, Root, Sequence};
use super::reuse::JobsSlot;
use super::{Candidate, CandidateOwner, CheckStep, Checks, Evidence, Phase, Profile, ProfileOwner};
use crate::Settings;
use crate::ci::io::process::{Captured, CapturedText, ProbeCapture, ProbedCapture, ProbedText};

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

#[derive(bevy_ecs::system::SystemParam)]
struct Results<'w, 's> {
    tree_slot_captured: Reads<'w, 's, Captured, TreeSlot>,
    runs_slot_probed_capture: Reads<'w, 's, ProbedCapture, RunsSlot>,
}

#[derive(Component)]
struct TreeSlot;

#[derive(Component)]
struct RunsSlot;

fn start(mut requests: StartRequests<'_, '_>, mut io: Io) {
    for (entity, invocation, context, settings, mut sequence) in &mut requests {
        if !(invocation.command == "dx.ci.checks-plan") {
            continue;
        }
        let checks = match Checks::settings(settings) {
            Ok(value) => value,
            Err(error) => {
                io.fail(entity, error);
                continue;
            }
        };
        let profiles = match super::CheckProfiles::try_from(settings) {
            Ok(value) => value.0,
            Err(error) => {
                io.fail(entity, error);
                continue;
            }
        };
        for (index, profile) in profiles.into_iter().enumerate() {
            io.commands.spawn((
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
            io.request(
                entity,
                &mut sequence,
                crate::ci::io::process::Capture::git(
                    &context.root,
                    &settings.0,
                    &["ls-tree", "-r", "-z", &checks.tree],
                ),
                TreeSlot,
            );
            io.commands.entity(entity).insert((checks, Phase::Tree));
        } else {
            io.commands.entity(entity).insert((checks, Phase::Emit));
        }
    }
}
fn fingerprint(
    mut roots: FingerprintRoots<'_, '_>,
    mut profiles: FingerprintProfiles<'_, '_>,
    mut io: Io,
    results: Results,
) {
    for (entity, checks, mut phase) in &mut roots {
        if *phase != Phase::Tree {
            continue;
        }
        let Some(result) = LatestRead::from((&results.tree_slot_captured, entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let text = match result {
            Ok(value) => value.to_owned(),
            Err(error) => {
                io.fail(entity, error);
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
                        io.fail(entity, error.to_string());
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
                io.fail(entity, "Failed to encode CI profile paths");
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
fn list_runs(mut roots: ListRunsRoots<'_, '_>, mut io: Io) {
    for (entity, checks, context, settings, mut phase, mut sequence) in &mut roots {
        if *phase != Phase::Runs {
            continue;
        }
        let endpoint = format!(
            "repos/{}/actions/workflows/ci.yml/runs?event=pull_request&branch={}&per_page=20",
            checks.repository,
            String::from(UrlSegment(&checks.branch))
        );
        io.request(
            entity,
            &mut sequence,
            ProbeCapture::from(crate::ci::io::process::Capture::process(
                &context.root,
                &settings.0,
                "gh",
                &["api", &endpoint],
            )),
            RunsSlot,
        );
        *phase = Phase::Candidate;
    }
}
fn next_run(
    mut roots: NextRunRoots<'_, '_>,
    runs: NextRunRuns<'_, '_>,
    mut io: Io,
    results: Results,
) {
    for (entity, mut checks, context, settings, mut phase, mut sequence) in &mut roots {
        if *phase != Phase::Candidate {
            continue;
        }
        let exists = runs.iter().any(|(_, owner, _)| owner.0 == entity);
        if !exists && checks.cursor == 0 {
            let Some(result) = LatestRead::from((&results.runs_slot_probed_capture, entity))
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
                io.commands.spawn((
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
        io.request(
            entity,
            &mut sequence,
            ProbeCapture::from(crate::ci::io::process::Capture::process(
                &context.root,
                &settings.0,
                "gh",
                &["api", &endpoint],
            )),
            JobsSlot,
        );
        *phase = Phase::Jobs;
    }
}

type StartRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static CliInvocation,
        &'static Context,
        &'static Settings,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Checks>, Without<Completed>),
>;
type FingerprintRoots<'w, 's> =
    Query<'w, 's, (Entity, &'static Checks, &'static mut Phase), (With<Root>, Without<Completed>)>;
type FingerprintProfiles<'w, 's> = Query<
    'w,
    's,
    (
        &'static Profile,
        &'static ProfileOwner,
        &'static mut Evidence,
    ),
    Without<crate::ci::io::Owner>,
>;
type ListRunsRoots<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Checks,
        &'static Context,
        &'static Settings,
        &'static mut Phase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Completed>),
>;
type NextRunRoots<'w, 's> = Query<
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
type NextRunRuns<'w, 's> =
    Query<'w, 's, (&'static Candidate, &'static CandidateOwner, &'static Order)>;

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

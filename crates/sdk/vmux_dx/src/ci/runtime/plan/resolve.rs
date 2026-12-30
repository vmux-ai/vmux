use std::path::PathBuf;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use serde_json::Value;
use vmux_ecs::cli::CliInvocation;

use super::super::{
    ActiveRoot, Completed, EnvText, IoRequest, LatestRead, PendingRead, ReadFilter, ReadRow,
    Sequence,
};
use super::{Phase, Plan, PlanFilter, PlanRow, PlanStep, UrlSegment};
use crate::Settings;
use crate::ci::runtime::io::fs::{Bytes, Location, ReadFile};
use crate::ci::runtime::io::process::{Capture, Captured, CapturedText};

pub(super) struct ResolvePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ResolvePhase {
    Inspect,
    Verify,
}

impl bevy_app::Plugin for ResolvePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (ResolvePhase::Inspect, ResolvePhase::Verify)
                .chain()
                .in_set(PlanStep::Resolve),
        )
        .add_systems(
            Update,
            (start, event, parents, tip)
                .chain()
                .in_set(ResolvePhase::Inspect),
        )
        .add_systems(
            Update,
            (fetched, ancestry, probe, merged)
                .chain()
                .in_set(ResolvePhase::Verify),
        );
    }
}

#[derive(Component)]
struct EventSlot;
#[derive(Component)]
struct ParentSlot;
#[derive(Component)]
struct TipSlot;
#[derive(Component)]
struct FetchSlot;
#[derive(Component)]
struct AncestorSlot;
#[derive(Component)]
struct DescendantSlot;
#[derive(Component)]
struct BaseTipSlot;
#[derive(Component)]
struct MergeSlot;
#[derive(Component)]
struct TreeSlot;
#[derive(Component)]
struct BaseVersionSlot;
#[derive(Component)]
struct HeadVersionSlot;

fn start(
    mut requests: Query<
        (Entity, &CliInvocation, &Settings, &mut Sequence),
        (ActiveRoot, Without<Plan>),
    >,
    mut commands: Commands,
) {
    for (entity, invocation, settings, mut sequence) in &mut requests {
        if !(invocation.command == "dx.ci.plan") {
            continue;
        }
        let repository = match EnvText::try_from((&settings.0, "GITHUB_REPOSITORY")) {
            Ok(value) => value.0,
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        if repository.split('/').count() != 2
            || repository.split('/').any(str::is_empty)
            || !repository
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_./".contains(&byte))
        {
            commands
                .entity(entity)
                .insert(Completed::from("Invalid CI repository"));
            continue;
        }
        let event = match EnvText::try_from((&settings.0, "GITHUB_EVENT_NAME")) {
            Ok(value) => value.0,
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        let checkout = match EnvText::try_from((&settings.0, "GITHUB_SHA")) {
            Ok(value) => value.0,
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        if let Err(error) = super::GitSha::try_from(checkout.as_str()) {
            commands.entity(entity).insert(Completed::from(error));
            continue;
        }
        let plan = Plan {
            repository,
            head: checkout.clone(),
            checkout,
            ..Plan::default()
        };
        if event == "pull_request" {
            let path = match EnvText::try_from((&settings.0, "GITHUB_EVENT_PATH")) {
                Ok(value) => PathBuf::from(value.0),
                Err(error) => {
                    commands.entity(entity).insert(Completed::from(error));
                    continue;
                }
            };
            let Some(parent) = path.parent() else {
                commands
                    .entity(entity)
                    .insert(Completed::from("Missing CI event parent"));
                continue;
            };
            let Some(name) = path.file_name() else {
                commands
                    .entity(entity)
                    .insert(Completed::from("Missing CI event filename"));
                continue;
            };
            commands.spawn(IoRequest::from((
                entity,
                &mut *sequence,
                ReadFile {
                    location: Location {
                        root: parent.into(),
                        relative: name.into(),
                    },
                    limit: 1024 * 1024,
                },
                EventSlot,
            )));
            commands.entity(entity).insert((plan, Phase::Event));
        } else {
            commands.entity(entity).insert((plan, Phase::Emit));
        }
    }
}
fn event(
    mut plans: Query<PlanRow, PlanFilter>,
    mut commands: Commands,
    event_slot_bytes: Query<ReadRow<Bytes>, ReadFilter<EventSlot>>,
) {
    for mut row in &mut plans {
        if *row.phase != Phase::Event {
            continue;
        }
        let entity = row.entity;
        let Some(bytes) = LatestRead::from((&event_slot_bytes, entity)).0 else {
            continue;
        };
        let payload: Value = match serde_json::from_slice(&bytes.0) {
            Ok(value) => value,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Completed::from(error.to_string()));
                continue;
            }
        };
        match super::PullRequestSpec::try_from(&payload) {
            Ok(spec) => {
                row.plan.head = spec.head;
                row.plan.supplied_base = spec.supplied_base;
                row.plan.base_branch = spec.base_branch;
            }
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        }
        let args = ["show", "-s", "--format=%P", &row.plan.checkout];
        commands.spawn(IoRequest::from((
            entity,
            &mut *row.sequence,
            Capture::from((&row.context.root, &row.settings.0, &args)),
            ParentSlot,
        )));
        *row.phase = Phase::Parents;
    }
}
fn parents(
    mut plans: Query<PlanRow, PlanFilter>,
    mut commands: Commands,
    parent_slot_captured: Query<ReadRow<Captured>, ReadFilter<ParentSlot>>,
) {
    for mut row in &mut plans {
        if *row.phase != Phase::Parents {
            continue;
        }
        let Some(result) = LatestRead::from((&parent_slot_captured, row.entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let value = match result {
            Ok(value) => value.to_owned(),
            Err(error) => {
                commands.entity(row.entity).insert(Completed::from(error));
                continue;
            }
        };
        let parents: Vec<_> = value.split_whitespace().collect();
        if parents.len() != 2 || parents[1] != row.plan.head {
            commands.entity(row.entity).insert(Completed::from(
                "PR checkout does not match its expected merge parents",
            ));
            continue;
        }
        row.plan.base = parents[0].into();
        if row.plan.base == row.plan.supplied_base {
            *row.phase = Phase::Merge;
        } else {
            let endpoint = format!(
                "repos/{}/branches/{}",
                row.plan.repository,
                String::from(UrlSegment(&row.plan.base_branch))
            );
            commands.spawn(IoRequest::from((
                row.entity,
                &mut *row.sequence,
                Capture::from((
                    &row.context.root,
                    &row.settings.0,
                    "gh",
                    &["api", &endpoint],
                )),
                TipSlot,
            )));
            *row.phase = Phase::Tip;
        }
    }
}
fn tip(
    mut plans: Query<PlanRow, PlanFilter>,
    mut commands: Commands,
    tip_slot_captured: Query<ReadRow<Captured>, ReadFilter<TipSlot>>,
) {
    for mut row in &mut plans {
        if *row.phase != Phase::Tip {
            continue;
        }
        let entity = row.entity;
        let Some(result) = LatestRead::from((&tip_slot_captured, entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let payload: Value = match result
            .and_then(|text| serde_json::from_str(text).map_err(|error| error.to_string()))
        {
            Ok(value) => value,
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        let Some(tip) = payload.pointer("/commit/sha").and_then(Value::as_str) else {
            commands
                .entity(entity)
                .insert(Completed::from("Missing target branch tip"));
            continue;
        };
        if let Err(error) = super::GitSha::try_from(tip) {
            commands.entity(entity).insert(Completed::from(error));
            continue;
        }
        let plan = &mut *row.plan;
        plan.tip = tip.into();
        let (root, env) = (&row.context.root, &row.settings.0);
        let args = [
            "fetch",
            "--no-tags",
            "origin",
            &plan.supplied_base,
            &plan.tip,
        ];
        commands.spawn(IoRequest::from((
            entity,
            &mut *row.sequence,
            Capture::from((root, env, &args)),
            FetchSlot,
        )));
        *row.phase = Phase::Fetch;
    }
}
fn fetched(
    mut plans: Query<PlanRow, PlanFilter>,
    mut commands: Commands,
    fetch_slot_captured: Query<ReadRow<Captured>, ReadFilter<FetchSlot>>,
) {
    for mut row in &mut plans {
        if *row.phase != Phase::Fetch {
            continue;
        }
        let entity = row.entity;
        let Some(result) = LatestRead::from((&fetch_slot_captured, entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        if let Err(error) = result {
            commands.entity(entity).insert(Completed::from(error));
            continue;
        }
        let (root, env, plan) = (&row.context.root, &row.settings.0, &*row.plan);
        let a1 = [
            "merge-base",
            "--is-ancestor",
            &plan.supplied_base,
            &plan.base,
        ];
        let a2 = ["merge-base", "--is-ancestor", &plan.base, &plan.tip];
        let b_tree = format!("{}^{{tree}}", plan.base);
        let t_tree = format!("{}^{{tree}}", plan.tip);
        commands.spawn(IoRequest::from((
            entity,
            &mut *row.sequence,
            Capture::from((root, env, &a1)),
            AncestorSlot,
        )));
        commands.spawn(IoRequest::from((
            entity,
            &mut *row.sequence,
            Capture::from((root, env, &a2)),
            DescendantSlot,
        )));
        commands.spawn(IoRequest::from((
            entity,
            &mut *row.sequence,
            Capture::from((root, env, &["rev-parse", &b_tree, &t_tree])),
            BaseTipSlot,
        )));
        *row.phase = Phase::Ancestry;
    }
}
fn ancestry(
    mut plans: Query<PlanRow, PlanFilter>,
    mut commands: Commands,
    ancestor_slot_captured: Query<ReadRow<Captured>, ReadFilter<AncestorSlot>>,
    descendant_slot_captured: Query<ReadRow<Captured>, ReadFilter<DescendantSlot>>,
    base_tip_slot_captured: Query<ReadRow<Captured>, ReadFilter<BaseTipSlot>>,
) {
    for mut row in &mut plans {
        if *row.phase != Phase::Ancestry {
            continue;
        }
        let Some(first) = LatestRead::from((&ancestor_slot_captured, row.entity)).0 else {
            continue;
        };
        let Some(second) = LatestRead::from((&descendant_slot_captured, row.entity)).0 else {
            continue;
        };
        let Some(trees) = LatestRead::from((&base_tip_slot_captured, row.entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let trees = match trees {
            Ok(trees) => trees,
            Err(error) => {
                commands.entity(row.entity).insert(Completed::from(error));
                continue;
            }
        };
        let trees = trees.lines().collect::<Vec<_>>();
        let equivalent = trees.len() == 2
            && trees
                .iter()
                .all(|tree| super::GitSha::try_from(*tree).is_ok())
            && trees[0] == trees[1];
        if !first.0.status.success()
            || (!second.0.status.success() && (second.0.status.code() != Some(1) || !equivalent))
        {
            commands.entity(row.entity).insert(Completed::from(
                "PR checkout base is outside target branch ancestry",
            ));
            continue;
        }
        if !second.0.status.success() {
            row.plan.base = row.plan.tip.clone();
        }
        *row.phase = Phase::Merge;
    }
}
fn probe(
    mut plans: Query<PlanRow, PlanFilter>,
    mut commands: Commands,
    merge_slot_captured: Query<ReadRow<Captured>, ReadFilter<MergeSlot>>,
) {
    for mut row in &mut plans {
        let entity = row.entity;
        if *row.phase != Phase::Merge
            || PendingRead::from((&merge_slot_captured, entity)).0
            || LatestRead::from((&merge_slot_captured, entity)).0.is_some()
        {
            continue;
        }
        let (root, env, plan) = (&row.context.root, &row.settings.0, &*row.plan);
        let merge = ["merge-tree", "--write-tree", &plan.base, &plan.head];
        let checkout_tree = format!("{}^{{tree}}", plan.checkout);
        let base_toml = format!("{}:Cargo.toml", plan.base);
        let head_toml = format!("{}:Cargo.toml", plan.head);
        commands.spawn(IoRequest::from((
            entity,
            &mut *row.sequence,
            Capture::from((root, env, &merge)),
            MergeSlot,
        )));
        commands.spawn(IoRequest::from((
            entity,
            &mut *row.sequence,
            Capture::from((root, env, &["rev-parse", &checkout_tree])),
            TreeSlot,
        )));
        commands.spawn(IoRequest::from((
            entity,
            &mut *row.sequence,
            Capture::from((root, env, &["show", &base_toml])),
            BaseVersionSlot,
        )));
        commands.spawn(IoRequest::from((
            entity,
            &mut *row.sequence,
            Capture::from((root, env, &["show", &head_toml])),
            HeadVersionSlot,
        )));
    }
}
fn merged(
    mut plans: Query<PlanRow, PlanFilter>,
    mut commands: Commands,
    merge_slot_captured: Query<ReadRow<Captured>, ReadFilter<MergeSlot>>,
    tree_slot_captured: Query<ReadRow<Captured>, ReadFilter<TreeSlot>>,
    base_version_slot_captured: Query<ReadRow<Captured>, ReadFilter<BaseVersionSlot>>,
    head_version_slot_captured: Query<ReadRow<Captured>, ReadFilter<HeadVersionSlot>>,
) {
    for mut row in &mut plans {
        if *row.phase != Phase::Merge {
            continue;
        }
        let (Some(tree), Some(actual), Some(base), Some(head)) = (
            LatestRead::from((&merge_slot_captured, row.entity)).0,
            LatestRead::from((&tree_slot_captured, row.entity)).0,
            LatestRead::from((&base_version_slot_captured, row.entity)).0,
            LatestRead::from((&head_version_slot_captured, row.entity)).0,
        ) else {
            continue;
        };
        let verified = CapturedText::try_from(tree).and_then(|tree| {
            let actual = CapturedText::try_from(actual)?.0;
            let base = CapturedText::try_from(base)?.0;
            let head = CapturedText::try_from(head)?.0;
            let tree = tree.0.lines().next().ok_or("Missing CI merge tree")?.trim();
            super::GitSha::try_from(tree)?;
            if actual.trim() != tree {
                return Err("PR checkout differs from expected base/head merge tree".into());
            }
            let release = super::WorkspaceVersion::try_from(base)?.0
                != super::WorkspaceVersion::try_from(head)?.0;
            Ok((tree.to_string(), release))
        });
        match verified {
            Ok((tree, release)) => {
                row.plan.tree = tree;
                row.plan.release = release;
                *row.phase = Phase::Presentation;
            }
            Err(error) => {
                commands.entity(row.entity).insert(Completed::from(error));
            }
        }
    }
}

use super::super::ActiveRoot;
use std::fmt::Write as _;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use serde_json::Value;
use vmux_ecs::cli::CliInvocation;

use super::super::{
    Completed, EnvText, IoRequest, LatestRead, PendingRead, ReadFilter, ReadRow, Sequence,
};
use super::{Phase, Plan, PlanFilter, PlanRow, PlanStep};
use crate::Settings;
use crate::ci::runtime::io::fs::{Bytes, Location, ReadFile};
use crate::ci::runtime::io::process::{Capture, Captured, CapturedText};

pub(super) struct ResolvePlugin;

impl bevy_app::Plugin for ResolvePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (start, event, parents, tip, fetched, ancestry, probe, merged)
                .chain()
                .in_set(PlanStep::Resolve),
        );
    }
}

#[derive(bevy_ecs::system::SystemParam)]
struct Results<'w, 's> {
    event_slot_bytes: Query<'w, 's, ReadRow<Bytes>, ReadFilter<EventSlot>>,
    ancestor_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<AncestorSlot>>,
    descendant_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<DescendantSlot>>,
    base_tip_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<BaseTipSlot>>,
    parent_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<ParentSlot>>,
    tip_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<TipSlot>>,
    fetch_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<FetchSlot>>,
    merge_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<MergeSlot>>,
    tree_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<TreeSlot>>,
    base_version_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<BaseVersionSlot>>,
    head_version_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<HeadVersionSlot>>,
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
        '_,
        '_,
        (
            Entity,
            &'static CliInvocation,
            &'static Settings,
            &'static mut Sequence,
        ),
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
            base: String::new(),
            supplied_base: String::new(),
            base_branch: String::new(),
            tip: String::new(),
            tree: String::new(),
            release: false,
            presentation_only: false,
        };
        if event == "pull_request" {
            let path = match EnvText::try_from((&settings.0, "GITHUB_EVENT_PATH")) {
                Ok(value) => std::path::PathBuf::from(value.0),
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
fn event(mut plans: Query<PlanRow, PlanFilter>, mut commands: Commands, results: Results) {
    for (entity, context, settings, mut plan, mut phase, mut sequence) in &mut plans {
        if *phase != Phase::Event {
            continue;
        }
        let Some(bytes) = LatestRead::from((&results.event_slot_bytes, entity)).0 else {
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
                plan.head = spec.head;
                plan.supplied_base = spec.supplied_base;
                plan.base_branch = spec.base_branch;
            }
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        }
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            Capture::git(
                &context.root,
                &settings.0,
                &["show", "-s", "--format=%P", &plan.checkout],
            ),
            ParentSlot,
        )));
        *phase = Phase::Parents;
    }
}
fn parents(mut plans: Query<PlanRow, PlanFilter>, mut commands: Commands, results: Results) {
    for (entity, context, settings, mut plan, mut phase, mut sequence) in &mut plans {
        if *phase != Phase::Parents {
            continue;
        }
        let Some(result) = LatestRead::from((&results.parent_slot_captured, entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let value = match result {
            Ok(value) => value.to_owned(),
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        let parents: Vec<_> = value.split_whitespace().collect();
        if parents.len() != 2 || parents[1] != plan.head {
            commands.entity(entity).insert(Completed::from(
                "PR checkout does not match its expected merge parents",
            ));
            continue;
        }
        plan.base = parents[0].into();
        if plan.base == plan.supplied_base {
            *phase = Phase::Merge;
        } else {
            let endpoint = format!(
                "repos/{}/branches/{}",
                plan.repository,
                String::from(UrlSegment(&plan.base_branch))
            );
            commands.spawn(IoRequest::from((
                entity,
                &mut *sequence,
                Capture::process(&context.root, &settings.0, "gh", &["api", &endpoint]),
                TipSlot,
            )));
            *phase = Phase::Tip;
        }
    }
}
fn tip(mut plans: Query<PlanRow, PlanFilter>, mut commands: Commands, results: Results) {
    for (entity, context, settings, mut plan, mut phase, mut sequence) in &mut plans {
        if *phase != Phase::Tip {
            continue;
        }
        let Some(result) = LatestRead::from((&results.tip_slot_captured, entity))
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
        plan.tip = tip.into();
        let (root, env) = (&context.root, &settings.0);
        let args = [
            "fetch",
            "--no-tags",
            "origin",
            &plan.supplied_base,
            &plan.tip,
        ];
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            Capture::git(root, env, &args),
            FetchSlot,
        )));
        *phase = Phase::Fetch;
    }
}
fn fetched(mut plans: Query<PlanRow, PlanFilter>, mut commands: Commands, results: Results) {
    for (entity, context, settings, plan, mut phase, mut sequence) in &mut plans {
        if *phase != Phase::Fetch {
            continue;
        }
        let Some(result) = LatestRead::from((&results.fetch_slot_captured, entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        if let Err(error) = result {
            commands.entity(entity).insert(Completed::from(error));
            continue;
        }
        let (root, env) = (&context.root, &settings.0);
        let a1 = [
            "merge-base",
            "--is-ancestor",
            &plan.supplied_base,
            &plan.base,
        ];
        let a2 = ["merge-base", "--is-ancestor", &plan.base, &plan.tip];
        let (b_tree, t_tree) = (
            format!("{}^{{tree}}", plan.base),
            format!("{}^{{tree}}", plan.tip),
        );
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            Capture::git(root, env, &a1),
            AncestorSlot,
        )));
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            Capture::git(root, env, &a2),
            DescendantSlot,
        )));
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            Capture::git(root, env, &["rev-parse", &b_tree, &t_tree]),
            BaseTipSlot,
        )));
        *phase = Phase::Ancestry;
    }
}
fn ancestry(mut plans: Query<PlanRow, PlanFilter>, mut commands: Commands, results: Results) {
    for (entity, _, _, mut plan, mut phase, _) in &mut plans {
        if *phase != Phase::Ancestry {
            continue;
        }
        let Some(first) = LatestRead::from((&results.ancestor_slot_captured, entity)).0 else {
            continue;
        };
        let Some(second) = LatestRead::from((&results.descendant_slot_captured, entity)).0 else {
            continue;
        };
        let Some(trees) = LatestRead::from((&results.base_tip_slot_captured, entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let trees = match trees {
            Ok(trees) => trees,
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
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
            commands.entity(entity).insert(Completed::from(
                "PR checkout base is outside target branch ancestry",
            ));
            continue;
        }
        if !second.0.status.success() {
            plan.base = plan.tip.clone();
        }
        *phase = Phase::Merge;
    }
}
fn probe(mut plans: Query<PlanRow, PlanFilter>, mut commands: Commands, results: Results) {
    for (entity, context, settings, plan, phase, mut sequence) in &mut plans {
        if *phase != Phase::Merge
            || PendingRead::from((&results.merge_slot_captured, entity)).0
            || LatestRead::from((&results.merge_slot_captured, entity))
                .0
                .is_some()
        {
            continue;
        }
        let (root, env) = (&context.root, &settings.0);
        let merge = ["merge-tree", "--write-tree", &plan.base, &plan.head];
        let checkout_tree = format!("{}^{{tree}}", plan.checkout);
        let base_toml = format!("{}:Cargo.toml", plan.base);
        let head_toml = format!("{}:Cargo.toml", plan.head);
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            Capture::git(root, env, &merge),
            MergeSlot,
        )));
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            Capture::git(root, env, &["rev-parse", &checkout_tree]),
            TreeSlot,
        )));
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            Capture::git(root, env, &["show", &base_toml]),
            BaseVersionSlot,
        )));
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            Capture::git(root, env, &["show", &head_toml]),
            HeadVersionSlot,
        )));
    }
}
fn merged(mut plans: Query<PlanRow, PlanFilter>, mut commands: Commands, results: Results) {
    for (entity, _, _, mut plan, mut phase, _) in &mut plans {
        if *phase != Phase::Merge {
            continue;
        }
        let (Some(tree), Some(actual), Some(base), Some(head)) = (
            LatestRead::from((&results.merge_slot_captured, entity)).0,
            LatestRead::from((&results.tree_slot_captured, entity)).0,
            LatestRead::from((&results.base_version_slot_captured, entity)).0,
            LatestRead::from((&results.head_version_slot_captured, entity)).0,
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
                plan.tree = tree;
                plan.release = release;
                *phase = Phase::Presentation;
            }
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
            }
        }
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

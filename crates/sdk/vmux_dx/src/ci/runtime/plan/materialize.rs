use super::super::{ActiveRoot, CiStepInvocation, CiStepInvocationItem};
use std::ffi::OsStr;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;

use super::super::{
    Completed, Context, IoEmit, IoRequest, LatestRead, ReadFilter, ReadRow, Sequence,
};
use super::PlanStep;
use crate::Settings;
use crate::ci::runtime::io::fs::{Print, Written};
use crate::ci::runtime::io::process::{Captured, CapturedText};

pub(super) struct MaterializePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum MaterializePhase {
    Prepare,
    Commit,
}

impl bevy_app::Plugin for MaterializePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (MaterializePhase::Prepare, MaterializePhase::Commit)
                .chain()
                .in_set(PlanStep::Materialize),
        )
        .add_systems(
            Update,
            (checkout_start, checkout_tree, checkout_date)
                .chain()
                .in_set(MaterializePhase::Prepare),
        )
        .add_systems(
            Update,
            (checkout_commit, checkout_finish)
                .chain()
                .in_set(MaterializePhase::Commit),
        );
    }
}

#[derive(Component)]
#[require(CheckoutPhase)]
struct Checkout {
    head: String,
    base: String,
    tree: String,
    commit: String,
}
#[derive(Component, Default, Clone, Copy, PartialEq, Eq)]
enum CheckoutPhase {
    #[default]
    Tree,
    Date,
    Commit,
    Checkout,
    Printed,
}
#[derive(Component)]
struct CheckoutTreeSlot;
#[derive(Component)]
struct DateSlot;
#[derive(Component)]
struct CommitSlot;
#[derive(Component)]
struct CheckoutSlot;
#[derive(Component)]
struct CheckoutPrintSlot;
fn checkout_start(
    mut requests: Query<'_, '_, CiStepInvocation, (ActiveRoot, Without<Checkout>)>,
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
        if !(invocation.command == "dx.ci.checkout") {
            continue;
        }
        let base = settings
            .0
            .get("VMUX_CI_BASE")
            .and_then(OsStr::to_str)
            .unwrap_or("")
            .to_owned();
        let head = settings
            .0
            .get("VMUX_CI_HEAD")
            .and_then(OsStr::to_str)
            .unwrap_or("")
            .to_owned();
        let tree = settings
            .0
            .get("VMUX_CI_TREE")
            .and_then(OsStr::to_str)
            .unwrap_or("")
            .to_owned();
        let request = Checkout {
            head,
            base,
            tree,
            commit: String::new(),
        };
        if request.base.is_empty() {
            commands.spawn(IoRequest::from((
                entity,
                &mut *sequence,
                crate::ci::runtime::io::process::Capture::git(
                    &context.root,
                    &settings.0,
                    &["rev-parse", "HEAD"],
                ),
                CommitSlot,
            )));
            commands
                .entity(entity)
                .insert((request, CheckoutPhase::Commit));
            continue;
        }
        if [&request.head, &request.base, &request.tree]
            .iter()
            .any(|value| super::GitSha::try_from(value.as_str()).is_err())
        {
            commands
                .entity(entity)
                .insert(Completed::from("Invalid CI checkout identifiers"));
            continue;
        }
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            crate::ci::runtime::io::process::Capture::git(
                &context.root,
                &settings.0,
                &["merge-tree", "--write-tree", &request.base, &request.head],
            ),
            CheckoutTreeSlot,
        )));
        commands
            .entity(entity)
            .insert((request, CheckoutPhase::Tree));
    }
}
fn checkout_tree(
    mut requests: Query<
        (
            Entity,
            &Context,
            &Settings,
            &mut Checkout,
            &mut CheckoutPhase,
            &mut Sequence,
        ),
        ActiveRoot,
    >,
    mut commands: Commands,
    checkout_tree_slot_captured: Query<'_, '_, ReadRow<Captured>, ReadFilter<CheckoutTreeSlot>>,
) {
    for (entity, context, settings, request, mut phase, mut sequence) in &mut requests {
        if *phase != CheckoutPhase::Tree {
            continue;
        }
        let Some(result) = LatestRead::from((&checkout_tree_slot_captured, entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let value = match result {
            Ok(value) => value.lines().next().unwrap_or("").trim().to_owned(),
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        if value != request.tree {
            commands
                .entity(entity)
                .insert(Completed::from("CI merge tree changed after planning"));
            continue;
        }
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            crate::ci::runtime::io::process::Capture::git(
                &context.root,
                &settings.0,
                &["show", "-s", "--format=%cI", &request.head],
            ),
            DateSlot,
        )));
        *phase = CheckoutPhase::Date;
    }
}
fn checkout_date(
    mut requests: Query<
        (
            Entity,
            &Context,
            &Settings,
            &mut Checkout,
            &mut CheckoutPhase,
            &mut Sequence,
        ),
        ActiveRoot,
    >,
    mut commands: Commands,
    date_slot_captured: Query<'_, '_, ReadRow<Captured>, ReadFilter<DateSlot>>,
) {
    for (entity, context, settings, request, mut phase, mut sequence) in &mut requests {
        if *phase != CheckoutPhase::Date {
            continue;
        }
        let Some(result) = LatestRead::from((&date_slot_captured, entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let date = match result {
            Ok(value) => value.trim().to_owned(),
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        let mut process = crate::ci::runtime::io::process::Capture::git(
            &context.root,
            &settings.0,
            &[
                "commit-tree",
                &request.tree,
                "-p",
                &request.base,
                "-p",
                &request.head,
            ],
        );
        for (key, value) in [
            ("GIT_AUTHOR_NAME", "CI"),
            ("GIT_COMMITTER_NAME", "CI"),
            ("GIT_AUTHOR_EMAIL", "ci@vmux.ai"),
            ("GIT_COMMITTER_EMAIL", "ci@vmux.ai"),
            ("GIT_AUTHOR_DATE", date.as_str()),
            ("GIT_COMMITTER_DATE", date.as_str()),
        ] {
            process.environment.set(key, value);
        }
        process.input = Some(b"CI merge validation\n".to_vec());
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            process,
            CommitSlot,
        )));
        *phase = CheckoutPhase::Commit;
    }
}
fn checkout_commit(
    mut requests: Query<
        (
            Entity,
            &Context,
            &Settings,
            &mut Checkout,
            &mut CheckoutPhase,
            &mut Sequence,
        ),
        ActiveRoot,
    >,
    mut commands: Commands,
    commit_slot_captured: Query<'_, '_, ReadRow<Captured>, ReadFilter<CommitSlot>>,
) {
    for (entity, context, settings, mut request, mut phase, mut sequence) in &mut requests {
        if *phase != CheckoutPhase::Commit {
            continue;
        }
        let Some(result) = LatestRead::from((&commit_slot_captured, entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let commit = match result {
            Ok(value) => value.trim().to_owned(),
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        if let Err(error) = super::GitSha::try_from(commit.as_str()) {
            commands.entity(entity).insert(Completed::from(error));
            continue;
        }
        request.commit = commit;
        if request.base.is_empty() {
            commands.spawn(IoEmit::from((
                entity,
                &mut *sequence,
                Print(format!("commit={}\n", request.commit).into_bytes()),
                CheckoutPrintSlot,
            )));
            *phase = CheckoutPhase::Printed;
        } else {
            commands.spawn(IoRequest::from((
                entity,
                &mut *sequence,
                crate::ci::runtime::io::process::Capture::git(
                    &context.root,
                    &settings.0,
                    &["checkout", "--detach", &request.commit],
                ),
                CheckoutSlot,
            )));
            *phase = CheckoutPhase::Checkout;
        }
    }
}
fn checkout_finish(
    mut requests: Query<
        (
            Entity,
            &Context,
            &Settings,
            &mut Checkout,
            &mut CheckoutPhase,
            &mut Sequence,
        ),
        ActiveRoot,
    >,
    mut commands: Commands,
    checkout_slot_captured: Query<'_, '_, ReadRow<Captured>, ReadFilter<CheckoutSlot>>,
    checkout_print_slot_written: Query<'_, '_, ReadRow<Written>, ReadFilter<CheckoutPrintSlot>>,
) {
    for (entity, _, _, request, mut phase, mut sequence) in &mut requests {
        if *phase == CheckoutPhase::Checkout {
            let Some(result) = LatestRead::from((&checkout_slot_captured, entity))
                .0
                .map(|c| CapturedText::try_from(c).map(|text| text.0))
            else {
                continue;
            };
            if let Err(error) = result {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
            commands.spawn(IoEmit::from((
                entity,
                &mut *sequence,
                Print(format!("commit={}\n", request.commit).into_bytes()),
                CheckoutPrintSlot,
            )));
            *phase = CheckoutPhase::Printed;
        } else if *phase == CheckoutPhase::Printed
            && LatestRead::from((&checkout_print_slot_written, entity))
                .0
                .is_some()
        {
            commands.entity(entity).insert(Completed(Ok(0)));
        }
    }
}

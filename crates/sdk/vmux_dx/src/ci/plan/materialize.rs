use std::ffi::OsStr;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::CliInvocation;

use super::super::{Completed, Context, Io, LatestRead, ReadFilter, ReadRow, Root, Sequence};
use super::PlanStep;
use crate::Settings;
use crate::ci::io::fs::{Print, Written};
use crate::ci::io::process::{Captured, CapturedText};

pub(super) struct MaterializePlugin;

impl bevy_app::Plugin for MaterializePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                checkout_start,
                checkout_tree,
                checkout_date,
                checkout_commit,
                checkout_finish,
            )
                .chain()
                .in_set(PlanStep::Materialize),
        );
    }
}

#[derive(bevy_ecs::system::SystemParam)]
struct Results<'w, 's> {
    checkout_print_slot_written: Query<'w, 's, ReadRow<Written>, ReadFilter<CheckoutPrintSlot>>,
    checkout_tree_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<CheckoutTreeSlot>>,
    date_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<DateSlot>>,
    commit_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<CommitSlot>>,
    checkout_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<CheckoutSlot>>,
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
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static CliInvocation,
            &'static Context,
            &'static Settings,
            &'static mut Sequence,
        ),
        (With<Root>, Without<Checkout>, Without<Completed>),
    >,
    mut io: Io,
) {
    for (entity, invocation, context, settings, mut sequence) in &mut requests {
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
            io.request(
                entity,
                &mut sequence,
                crate::ci::io::process::Capture::git(
                    &context.root,
                    &settings.0,
                    &["rev-parse", "HEAD"],
                ),
                CommitSlot,
            );
            io.commands
                .entity(entity)
                .insert((request, CheckoutPhase::Commit));
            continue;
        }
        if [&request.head, &request.base, &request.tree]
            .iter()
            .any(|value| super::GitSha::try_from(value.as_str()).is_err())
        {
            io.fail(entity, "Invalid CI checkout identifiers");
            continue;
        }
        io.request(
            entity,
            &mut sequence,
            crate::ci::io::process::Capture::git(
                &context.root,
                &settings.0,
                &["merge-tree", "--write-tree", &request.base, &request.head],
            ),
            CheckoutTreeSlot,
        );
        io.commands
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
        (With<Root>, Without<Completed>),
    >,
    mut io: Io,
    results: Results,
) {
    for (entity, context, settings, request, mut phase, mut sequence) in &mut requests {
        if *phase != CheckoutPhase::Tree {
            continue;
        }
        let Some(result) = LatestRead::from((&results.checkout_tree_slot_captured, entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let value = match result {
            Ok(value) => value.lines().next().unwrap_or("").trim().to_owned(),
            Err(error) => {
                io.fail(entity, error);
                continue;
            }
        };
        if value != request.tree {
            io.fail(entity, "CI merge tree changed after planning");
            continue;
        }
        io.request(
            entity,
            &mut sequence,
            crate::ci::io::process::Capture::git(
                &context.root,
                &settings.0,
                &["show", "-s", "--format=%cI", &request.head],
            ),
            DateSlot,
        );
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
        (With<Root>, Without<Completed>),
    >,
    mut io: Io,
    results: Results,
) {
    for (entity, context, settings, request, mut phase, mut sequence) in &mut requests {
        if *phase != CheckoutPhase::Date {
            continue;
        }
        let Some(result) = LatestRead::from((&results.date_slot_captured, entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let date = match result {
            Ok(value) => value.trim().to_owned(),
            Err(error) => {
                io.fail(entity, error);
                continue;
            }
        };
        let mut process = crate::ci::io::process::Capture::git(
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
        io.request(entity, &mut sequence, process, CommitSlot);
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
        (With<Root>, Without<Completed>),
    >,
    mut io: Io,
    results: Results,
) {
    for (entity, context, settings, mut request, mut phase, mut sequence) in &mut requests {
        if *phase != CheckoutPhase::Commit {
            continue;
        }
        let Some(result) = LatestRead::from((&results.commit_slot_captured, entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let commit = match result {
            Ok(value) => value.trim().to_owned(),
            Err(error) => {
                io.fail(entity, error);
                continue;
            }
        };
        if let Err(error) = super::GitSha::try_from(commit.as_str()) {
            io.fail(entity, error);
            continue;
        }
        request.commit = commit;
        if request.base.is_empty() {
            io.emit(
                entity,
                &mut sequence,
                Print(format!("commit={}\n", request.commit).into_bytes()),
                CheckoutPrintSlot,
            );
            *phase = CheckoutPhase::Printed;
        } else {
            io.request(
                entity,
                &mut sequence,
                crate::ci::io::process::Capture::git(
                    &context.root,
                    &settings.0,
                    &["checkout", "--detach", &request.commit],
                ),
                CheckoutSlot,
            );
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
        (With<Root>, Without<Completed>),
    >,
    mut io: Io,
    results: Results,
) {
    for (entity, _, _, request, mut phase, mut sequence) in &mut requests {
        if *phase == CheckoutPhase::Checkout {
            let Some(result) = LatestRead::from((&results.checkout_slot_captured, entity))
                .0
                .map(|c| CapturedText::try_from(c).map(|text| text.0))
            else {
                continue;
            };
            if let Err(error) = result {
                io.fail(entity, error);
                continue;
            }
            io.emit(
                entity,
                &mut sequence,
                Print(format!("commit={}\n", request.commit).into_bytes()),
                CheckoutPrintSlot,
            );
            *phase = CheckoutPhase::Printed;
        } else if *phase == CheckoutPhase::Printed
            && LatestRead::from((&results.checkout_print_slot_written, entity))
                .0
                .is_some()
        {
            io.commands.entity(entity).insert(Completed(Ok(0)));
        }
    }
}

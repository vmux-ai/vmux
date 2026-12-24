use std::collections::BTreeSet;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::Cwd;
use vmux_ecs::cli::CliResult;

use super::{Choice, Input, Inspected, Location, Scan, Scanned, Step, Worktree};
use crate::Completed;
use crate::project_config::ProjectConfigLoader;
use crate::project_kind::ProjectKind;
use crate::repository::Checkout;

pub(super) struct ResolutionPlugin;

impl bevy_app::Plugin for ResolutionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (settle, choose, finish).chain().in_set(Step::Select),
        );
    }
}

type Settling<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Children),
    (With<Scanned>, Without<Inspected>, Without<CliResult>),
>;

fn settle(
    requests: Settling,
    completed: Query<Entity, (With<Scan>, With<Completed>)>,
    scans: Query<Entity, With<Scan>>,
    worktrees: Query<(Entity, &Cwd, &Worktree, &ChildOf)>,
    mut commands: Commands,
) {
    for (request, children) in &requests {
        if children
            .iter()
            .any(|child| scans.contains(child) && !completed.contains(child))
        {
            continue;
        }
        let mut paths = BTreeSet::new();
        for (entity, cwd, worktree, parent) in &worktrees {
            if parent.parent() == request && !worktree.cloud && !paths.insert(cwd.0.clone()) {
                commands.entity(entity).despawn();
            }
        }
        commands.entity(request).insert(Inspected);
    }
}

type Choosing<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Input, &'static Location),
    (With<Inspected>, Without<Choice>, Without<CliResult>),
>;

fn choose(
    requests: Choosing,
    worktrees: Query<(Entity, &Cwd, &Worktree, &ChildOf)>,
    mut commands: Commands,
) {
    if crate::platform::SignalPending::from(()).0.is_some() {
        return;
    }
    for (request, input, location) in &requests {
        let Some(name) = &input.branch else {
            commands.entity(request).insert(Choice(location.0));
            continue;
        };
        let mut best = None;
        let mut ambiguous = false;
        for (entity, folder, worktree, parent) in &worktrees {
            if parent.parent() != request {
                continue;
            }
            let rank = if worktree.branch.as_deref() == Some(name.as_os_str()) {
                if worktree.cloud { 0 } else { 1 }
            } else if folder.0.file_name() == Some(name.as_os_str()) {
                if worktree.cloud { 2 } else { 3 }
            } else {
                continue;
            };
            match best {
                None => {
                    best = Some((entity, rank));
                    ambiguous = false;
                }
                Some((_, previous)) if rank < previous => {
                    best = Some((entity, rank));
                    ambiguous = false;
                }
                Some((_, previous)) if rank == previous => ambiguous = true,
                _ => {}
            }
        }
        if ambiguous {
            let error = if best.is_some_and(|(_, rank)| rank >= 2) {
                "Worktree alias is ambiguous; use the full branch name"
            } else {
                "Branch matches multiple worktrees"
            };
            commands
                .entity(request)
                .insert(CliResult(Err(error.into())));
        } else if let Some((entity, _)) = best {
            commands.entity(request).insert(Choice(entity));
        } else {
            commands.entity(request).insert(CliResult(Err(
                "Branch has no worktree; create its worktree explicitly first".into(),
            )));
        }
    }
}

type Finishing<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Input, &'static Choice),
    (Without<Checkout>, Without<CliResult>),
>;

fn finish(requests: Finishing, folders: Query<&Cwd>, mut commands: Commands) {
    if crate::platform::SignalPending::from(()).0.is_some() {
        return;
    }
    for (entity, input, choice) in &requests {
        let Ok(folder) = folders.get(choice.0) else {
            continue;
        };
        let mut root = folder.0.clone();
        let is_cloud = root.join("dx/vmux.ron").is_file()
            || root.join("dx/feature.ron").is_file()
            || root.join("docker-compose.yml").is_file()
            || root.join(".gitmodules").is_file();
        let is_external = input.allow_external && !is_cloud && ProjectKind::is_external_root(&root);
        if !is_external && !ProjectConfigLoader::has_manifest(&root) {
            let nested = root.join("client");
            if ProjectConfigLoader::has_manifest(&nested) {
                root = nested;
            } else if let Some(sibling) = root.parent().map(|parent| parent.join("vmux"))
                && ProjectConfigLoader::has_manifest(&sibling)
            {
                root = sibling;
            }
        }
        if !is_external && !ProjectConfigLoader::has_manifest(&root) {
            commands.entity(entity).insert(CliResult(Err(
                "Selected checkout has no initialized Vmux project manifest (vmux.toml)".into(),
            )));
            continue;
        }
        let root = match root.canonicalize() {
            Ok(root) => root,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(CliResult(Err(error.to_string())));
                continue;
            }
        };
        match crate::repository::ConfiguredTarget::try_from((
            root.as_path(),
            std::env::var_os("CARGO_TARGET_DIR").as_deref(),
            std::env::var_os("CARGO_BUILD_TARGET").as_deref(),
        )) {
            Ok(configured) => {
                commands.entity(entity).insert(Checkout {
                    root,
                    target: configured.target,
                    build_target: configured.build_target,
                });
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(CliResult(Err(error.to_string())));
            }
        }
    }
}

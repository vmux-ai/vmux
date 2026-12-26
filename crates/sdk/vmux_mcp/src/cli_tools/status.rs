use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::OperationState;
use vmux_ecs::cli::CliOutcome;

use super::{
    PendingToolStatus, Reported, Stage, StatusCancelled, StatusDiscovery, StatusPlan,
    StatusSnapshot, StatusSource,
};
use crate::dotfiles::{
    DiscoverDotfilePackages, DiscoveredDotfilePackages, DotfilePlan, PlanDotfilePackage,
};
use vmux_tool::storage::{ReadOutcome, StoreLease};
use vmux_tool::{ToolOperationFailed, ToolStore};

pub(super) struct StatusCliPlugin;

impl Plugin for StatusCliPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (execute, cancelled, discovered, reported)
                .chain()
                .in_set(Stage::Status),
        );
    }
}

fn execute(
    requests: Query<
        (
            Entity,
            Option<&ToolStore>,
            &StatusSource,
            &ReadOutcome,
            Option<&StoreLease>,
            Has<StatusCancelled>,
        ),
        With<PendingToolStatus>,
    >,
    mut commands: Commands,
) {
    for (entity, store, source, loaded, lease, cancelled) in &requests {
        commands
            .entity(entity)
            .remove::<(PendingToolStatus, ReadOutcome)>();
        let manifest = match &loaded.0 {
            Ok(manifest) => manifest,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(CliOutcome(Err(error.clone())))
                    .remove::<(StoreLease, StatusSource, StatusCancelled)>();
                continue;
            }
        };
        let Some(lease) = lease else {
            commands
                .entity(entity)
                .insert(CliOutcome(Err(
                    "tool status read did not retain its store lease".into(),
                )))
                .remove::<(StatusSource, StatusCancelled)>();
            continue;
        };
        let Some(store) = store.filter(|store| {
            !cancelled && **store == source.0 && store.execution.owns_lease(&lease._lease)
        }) else {
            commands
                .entity(entity)
                .insert(CliOutcome(Err("tool status source changed".into())))
                .remove::<(StoreLease, StatusSource, StatusCancelled)>();
            continue;
        };
        println!("{}", store.paths.root().display());
        for (provider, packages) in &manifest.packages {
            println!("{provider} ({})", packages.len());
            for package in packages {
                println!("  {package}");
            }
        }
        if let Ok(mcp) = crate::mcp_config::McpConfigStore::at(store.paths.config_dir()).read()
            && !mcp.servers.is_empty()
        {
            println!("mcp ({})", mcp.servers.len());
            for (name, entry) in &mcp.servers {
                let kind = match entry {
                    crate::mcp_config::McpServerOverride::Define(
                        crate::mcp_config::McpServerSpec::Stdio { .. },
                    ) => "stdio",
                    crate::mcp_config::McpServerOverride::Define(
                        crate::mcp_config::McpServerSpec::Http { .. },
                    ) => "http",
                    crate::mcp_config::McpServerOverride::Define(
                        crate::mcp_config::McpServerSpec::Sse { .. },
                    ) => "sse",
                    crate::mcp_config::McpServerOverride::Enable => "enabled",
                    crate::mcp_config::McpServerOverride::Disable => "disabled",
                    crate::mcp_config::McpServerOverride::Patch(_) => "patch",
                };
                println!("  {name} · {kind}");
            }
        }
        commands.entity(entity).insert((
            StatusSource(store.clone()),
            StatusSnapshot(manifest.clone()),
        ));
        commands.spawn((
            vmux_ecs::OperationBundle::named("tool.dotfile.status.discovery"),
            vmux_ecs::OperationRetained,
            bevy_ecs::hierarchy::ChildOf(entity),
            StatusDiscovery,
            store.clone(),
            crate::dotfile_ops::SharedReadLease {
                store: store.clone(),
            },
            lease.clone(),
            DiscoverDotfilePackages,
        ));
    }
}

fn discovered(
    discovery: Query<
        (
            Entity,
            &ChildOf,
            Option<&DiscoveredDotfilePackages>,
            Option<&ToolOperationFailed>,
            Has<vmux_tool::ToolOperationFinished>,
        ),
        With<StatusDiscovery>,
    >,
    status: Query<
        (
            &StatusSource,
            &StatusSnapshot,
            &StoreLease,
            Has<StatusCancelled>,
        ),
        Without<CliOutcome>,
    >,
    work: Query<&crate::dotfile_ops::Work>,
    mut commands: Commands,
) {
    for (entity, parent, packages, error, _) in &discovery {
        let Ok((source, snapshot, lease, cancelled)) = status.get(parent.parent()) else {
            continue;
        };
        if cancelled && !work.iter().any(|item| item.requester == entity) {
            commands
                .entity(parent.parent())
                .insert(CliOutcome(Err("tool status source changed".into())))
                .remove::<(
                    StatusSource,
                    StatusSnapshot,
                    ToolStore,
                    StatusCancelled,
                    StoreLease,
                )>();
            commands.entity(entity).despawn();
            continue;
        }
        if let Some(error) = error {
            commands
                .entity(parent.parent())
                .insert(CliOutcome(Err(error.0.clone())))
                .remove::<(StatusSource, StatusSnapshot, ToolStore, StoreLease)>();
            commands.entity(entity).despawn();
            continue;
        }
        let Some(packages) = packages else {
            continue;
        };
        let mut names = packages.packages.clone();
        for name in &snapshot.0.dotfiles.packages {
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
        names.sort();
        if names.is_empty() {
            commands
                .entity(parent.parent())
                .insert(CliOutcome::default())
                .remove::<(StatusSource, StatusSnapshot, ToolStore, StoreLease)>();
        } else {
            println!("dotfiles ({})", names.len());
            for (order, name) in names.into_iter().enumerate() {
                commands.spawn((
                    vmux_ecs::OperationBundle::named("tool.dotfile.status.plan"),
                    vmux_ecs::OperationRetained,
                    ChildOf(parent.parent()),
                    StatusPlan,
                    Name::new(name.clone()),
                    vmux_ecs::Order(
                        u32::try_from(order).expect("bounded dotfile status package count"),
                    ),
                    source.0.clone(),
                    crate::dotfile_ops::SharedReadLease {
                        store: source.0.clone(),
                    },
                    lease.clone(),
                    PlanDotfilePackage::new(name),
                ));
            }
        }
        commands.entity(entity).despawn();
    }
}

fn reported(
    status: Query<(Entity, &StatusSnapshot, Has<StatusCancelled>), Without<CliOutcome>>,
    mut plans: Query<
        (
            Entity,
            &ChildOf,
            &Name,
            &vmux_ecs::Order,
            Option<&DotfilePlan>,
            Option<&ToolOperationFailed>,
            Has<Reported>,
            Has<vmux_tool::ToolOperationFinished>,
        ),
        With<StatusPlan>,
    >,
    discovery: Query<&ChildOf, With<StatusDiscovery>>,
    work: Query<&crate::dotfile_ops::Work>,
    mut commands: Commands,
) {
    for (entity, snapshot, cancelled) in &status {
        if discovery.iter().any(|parent| parent.parent() == entity) {
            continue;
        }
        let mut ordered = Vec::new();
        for (plan, parent, _, order, _, _, reported, _) in &plans {
            if parent.parent() == entity && !reported {
                ordered.push((order.0, plan));
            }
        }
        ordered.sort_by_key(|(order, _)| *order);
        let mut pending = false;
        for (_, plan) in ordered {
            let Ok((_, _, name, _, output, error, _, _)) = plans.get_mut(plan) else {
                continue;
            };
            if cancelled && !work.iter().any(|item| item.requester == plan) {
            } else if let Some(output) = output {
                println!(
                    "  {}{} · {} linked · {} missing · {} conflicts",
                    name.as_str(),
                    if snapshot
                        .0
                        .dotfiles
                        .packages
                        .iter()
                        .any(|package| package == name.as_str())
                    {
                        " [managed]"
                    } else {
                        ""
                    },
                    output
                        .links
                        .iter()
                        .filter(|link| link.state == crate::dotfiles::DotfileLinkState::Linked)
                        .count(),
                    output
                        .links
                        .iter()
                        .filter(|link| link.state == crate::dotfiles::DotfileLinkState::Missing)
                        .count(),
                    output
                        .links
                        .iter()
                        .filter(|link| link.state == crate::dotfiles::DotfileLinkState::Conflict)
                        .count()
                );
            } else if let Some(error) = error {
                println!("  {} · {}", name.as_str(), error.0);
            } else {
                pending = true;
                break;
            }
            commands.entity(plan).insert(Reported);
        }
        if pending {
            continue;
        }
        for (plan, parent, ..) in &plans {
            if parent.parent() == entity {
                commands.entity(plan).despawn();
            }
        }
        let result = if cancelled {
            CliOutcome(Err("tool status source changed".into()))
        } else {
            CliOutcome::default()
        };
        commands.entity(entity).insert(result).remove::<(
            StatusSource,
            StatusSnapshot,
            ToolStore,
            StatusCancelled,
            StoreLease,
        )>();
    }
}

fn cancelled(
    status: Query<
        (
            Entity,
            &StatusSource,
            Option<&ToolStore>,
            Option<&OperationState>,
        ),
        Without<CliOutcome>,
    >,
    mut children: Query<
        (&ChildOf, &mut OperationState),
        (
            Or<(With<StatusPlan>, With<StatusDiscovery>)>,
            Without<StatusSource>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, source, current, state) in &status {
        let valid = current == Some(&source.0)
            && state.is_none_or(|state| {
                matches!(state, OperationState::Pending | OperationState::Running)
            });
        if valid {
            continue;
        }
        commands.entity(entity).insert(StatusCancelled);
        for (parent, mut state) in &mut children {
            if parent.parent() == entity {
                *state = OperationState::Canceled;
            }
        }
    }
}

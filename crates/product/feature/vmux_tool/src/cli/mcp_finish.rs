use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::CliResult;

use super::{
    McpCliTarget, Stage, WaitingMcpAuth, WaitingMcpDoctor, WaitingMcpList, WaitingMcpMutation,
    WaitingMcpSync, WaitingMcpTrust,
};

pub(super) struct McpFinishPlugin;

impl Plugin for McpFinishPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                complete_list,
                advance_trust,
                complete_auth,
                complete_doctor,
                complete_sync,
                complete_mutation,
            )
                .chain()
                .in_set(Stage::CompleteMcp),
        );
    }
}

fn complete_list(
    requests: Query<(Entity, &crate::McpResolveResult), (With<WaitingMcpList>, Without<CliResult>)>,
    mut commands: Commands,
) {
    for (entity, result) in &requests {
        for warning in &result.diagnostics {
            eprintln!("warning: {warning}");
        }
        if result.servers.is_empty() {
            println!("no MCP servers configured");
        } else {
            for server in &result.servers {
                let status = if !server.trusted {
                    "untrusted"
                } else if server.enabled {
                    "enabled"
                } else {
                    "disabled"
                };
                println!(
                    "{} · {} · {} · {} · {}",
                    server.id,
                    server.spec.transport_label(),
                    status,
                    server.source.label(),
                    server.spec.target_summary()
                );
            }
        }
        commands
            .entity(entity)
            .insert(CliResult::default())
            .remove::<(WaitingMcpList, crate::McpResolveResult)>();
    }
}

fn advance_trust(
    requests: Query<(Entity, &WaitingMcpTrust, &crate::McpResolveResult), Without<CliResult>>,
    mut commands: Commands,
) {
    for (entity, trust, result) in &requests {
        let Some(server) = result.servers.iter().find(|server| server.id == trust.id) else {
            commands
                .entity(entity)
                .insert(CliResult(Err(format!(
                    "MCP server not found: {}",
                    trust.id
                ))))
                .remove::<(WaitingMcpTrust, crate::McpResolveResult)>();
            continue;
        };
        let (Some(repo_root), Some(digest)) = (&server.repo_root, &server.digest) else {
            println!("{} does not require workspace trust", trust.id);
            commands
                .entity(entity)
                .insert(CliResult::default())
                .remove::<(WaitingMcpTrust, crate::McpResolveResult)>();
            continue;
        };
        commands
            .entity(entity)
            .remove::<(WaitingMcpTrust, crate::McpResolveResult)>()
            .insert((
                WaitingMcpMutation,
                crate::McpApproveTrust {
                    trust_path: trust.trust_path.clone(),
                    repo_root: repo_root.clone(),
                    id: trust.id.clone(),
                    digest: digest.clone(),
                },
            ));
    }
}

fn complete_auth(
    requests: Query<(Entity, &WaitingMcpAuth, &crate::McpResolveResult), Without<CliResult>>,
    mut commands: Commands,
) {
    for (entity, auth, result) in &requests {
        let outcome = crate::McpOauthFlow::for_profile(auth.profile.clone(), auth.paths.clone())
            .and_then(|flow| {
                flow.authorize_resolved(result, &auth.id, |authorize_url| {
                    println!("Open to authenticate {}: {authorize_url}", auth.id);
                    #[cfg(target_os = "macos")]
                    let _ = std::process::Command::new("open")
                        .arg(authorize_url)
                        .status();
                    #[cfg(target_os = "linux")]
                    let _ = std::process::Command::new("xdg-open")
                        .arg(authorize_url)
                        .status();
                    Ok(())
                })
            })
            .map(|()| {
                println!("authenticated MCP server {}", auth.id);
                0
            });
        commands
            .entity(entity)
            .insert(CliResult(outcome))
            .remove::<(WaitingMcpAuth, crate::McpResolveResult)>();
    }
}

fn complete_doctor(
    requests: Query<(Entity, &WaitingMcpDoctor, &crate::McpResolveResult), Without<CliResult>>,
    mut commands: Commands,
) {
    for (entity, doctor, result) in &requests {
        let oauth =
            crate::McpOauthFlow::for_profile(doctor.profile.clone(), doctor.paths.clone()).ok();
        let report = crate::McpDoctor::report(
            &doctor.home,
            &result.servers,
            &result.diagnostics,
            oauth.as_ref(),
        );
        for line in report {
            println!("{line}");
        }
        commands
            .entity(entity)
            .insert(CliResult::default())
            .remove::<(WaitingMcpDoctor, crate::McpResolveResult)>();
    }
}

fn complete_sync(
    requests: Query<(Entity, &WaitingMcpSync, &crate::McpResolveResult), Without<CliResult>>,
    mut commands: Commands,
) {
    for (entity, sync, result) in &requests {
        let target_path = sync.agent.config_path(&sync.home);
        let existing = match crate::driver::fs::LocalFs::read_bounded_regular_to_string(
            &target_path,
            crate::driver::fs::LocalFs::MAX_CONFIG_READ_BYTES,
        ) {
            Ok(content) => Ok(Some(content)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("failed to read {}: {error}", target_path.display())),
        };
        let proxy_binary = std::env::current_exe()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_else(|_| "vmux".to_string());
        let outcome = existing
            .and_then(|existing| {
                crate::McpSync::render(
                    sync.agent,
                    existing.as_deref(),
                    result,
                    &proxy_binary,
                    &sync.profile_name,
                    sync.cwd.as_deref(),
                )
            })
            .and_then(|rendered| {
                if sync.dry_run {
                    println!("{rendered}");
                    return Ok(0);
                }
                if let Some(parent) = target_path.parent() {
                    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
                }
                vmux_path::AtomicFile::write(&target_path, rendered.as_bytes())
                    .map_err(|error| error.to_string())?;
                println!("synced MCP servers to {}", target_path.display());
                Ok(0)
            });
        commands
            .entity(entity)
            .insert(CliResult(outcome))
            .remove::<(WaitingMcpSync, crate::McpResolveResult)>();
    }
}

fn complete_mutation(
    requests: Query<
        (Entity, &crate::McpMutationResult),
        (With<WaitingMcpMutation>, Without<CliResult>),
    >,
    mut commands: Commands,
) {
    for (entity, outcome) in &requests {
        let result = match &outcome.0 {
            Ok(message) => {
                println!("{message}");
                CliResult::default()
            }
            Err(error) => CliResult(Err(error.clone())),
        };
        commands.entity(entity).insert(result).remove::<(
            WaitingMcpMutation,
            McpCliTarget,
            crate::McpMutationResult,
        )>();
    }
}

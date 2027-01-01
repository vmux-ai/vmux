use std::env;
use std::io::ErrorKind;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::CliOutcome;
use vmux_path::BoundedSymlink;
use vmux_tool::io::MAX_CONFIG_READ_BYTES;

use super::{
    McpCliTarget, Stage, WaitingMcpAuth, WaitingMcpDoctor, WaitingMcpList, WaitingMcpMutation,
    WaitingMcpSync, WaitingMcpTrust,
};
use crate::platform::OpenedExternalUrl;
use crate::storage::CreateDirectory;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum FinishPhase {
    Read,
    Apply,
}

pub(super) struct McpFinishPlugin;

impl Plugin for McpFinishPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (FinishPhase::Read, FinishPhase::Apply)
                .chain()
                .in_set(Stage::CompleteMcp),
        )
        .add_systems(
            Update,
            (complete_list, advance_trust, complete_auth)
                .chain()
                .in_set(FinishPhase::Read),
        )
        .add_systems(
            Update,
            (complete_doctor, complete_sync, complete_mutation)
                .chain()
                .in_set(FinishPhase::Apply),
        );
    }
}

fn complete_list(
    requests: Query<
        (Entity, &crate::McpResolveOutcome, &crate::ResolvedServers),
        (With<WaitingMcpList>, Without<CliOutcome>),
    >,
    mut commands: Commands,
) {
    for (entity, result, servers) in &requests {
        for warning in &result.diagnostics {
            eprintln!("warning: {warning}");
        }
        if servers.0.is_empty() {
            println!("no MCP servers configured");
        } else {
            for server in &servers.0 {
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
                    <&'static str>::from(&server.spec),
                    status,
                    <&'static str>::from(server.source),
                    String::from(&server.spec)
                );
            }
        }
        commands
            .entity(entity)
            .insert(CliOutcome::default())
            .remove::<(
                WaitingMcpList,
                crate::McpResolveOutcome,
                crate::ResolvedServers,
            )>();
    }
}

fn advance_trust(
    requests: Query<(Entity, &WaitingMcpTrust, &crate::ResolvedServers), Without<CliOutcome>>,
    mut commands: Commands,
) {
    for (entity, trust, servers) in &requests {
        let Some(server) = servers.0.iter().find(|server| server.id == trust.id) else {
            commands
                .entity(entity)
                .insert(CliOutcome(Err(format!(
                    "MCP server not found: {}",
                    trust.id
                ))))
                .remove::<(
                    WaitingMcpTrust,
                    crate::McpResolveOutcome,
                    crate::ResolvedServers,
                )>();
            continue;
        };
        let (Some(repo_root), Some(digest)) = (&server.repo_root, &server.digest) else {
            println!("{} does not require workspace trust", trust.id);
            commands
                .entity(entity)
                .insert(CliOutcome::default())
                .remove::<(
                    WaitingMcpTrust,
                    crate::McpResolveOutcome,
                    crate::ResolvedServers,
                )>();
            continue;
        };
        commands
            .entity(entity)
            .remove::<(
                WaitingMcpTrust,
                crate::McpResolveOutcome,
                crate::ResolvedServers,
            )>()
            .insert((
                WaitingMcpMutation,
                crate::ApproveTrust {
                    trust_path: trust.trust_path.clone(),
                    repo_root: repo_root.clone(),
                    id: trust.id.clone(),
                    digest: digest.clone(),
                },
            ));
    }
}

fn complete_auth(
    requests: Query<(Entity, &WaitingMcpAuth, &crate::ResolvedServers), Without<CliOutcome>>,
    mut commands: Commands,
) {
    for (entity, auth, servers) in &requests {
        let outcome = crate::OauthFlow::try_from((auth.profile.clone(), auth.paths.clone()))
            .and_then(|flow| {
                crate::mcp_oauth::OauthAuthorized::try_from((
                    &flow,
                    servers.0.as_slice(),
                    auth.id.as_str(),
                    |authorize_url: &str| {
                        println!("Open to authenticate {}: {authorize_url}", auth.id);
                        let _ = OpenedExternalUrl::try_from(authorize_url);
                        Ok(())
                    },
                ))
            })
            .map(|_| {
                println!("authenticated MCP server {}", auth.id);
                0
            })
            .map_err(|error| error.to_string());
        commands
            .entity(entity)
            .insert(CliOutcome(outcome))
            .remove::<(
                WaitingMcpAuth,
                crate::McpResolveOutcome,
                crate::ResolvedServers,
            )>();
    }
}

fn complete_doctor(
    requests: Query<
        (
            Entity,
            &WaitingMcpDoctor,
            &crate::McpResolveOutcome,
            &crate::ResolvedServers,
        ),
        Without<CliOutcome>,
    >,
    mut commands: Commands,
) {
    for (entity, doctor, result, servers) in &requests {
        let oauth = crate::OauthFlow::try_from((doctor.profile.clone(), doctor.paths.clone())).ok();
        let report = crate::Doctor::from((
            doctor.home.as_path(),
            servers.0.as_slice(),
            result.diagnostics.as_slice(),
            oauth.as_ref(),
        ));
        for line in report.lines {
            println!("{line}");
        }
        commands
            .entity(entity)
            .insert(CliOutcome::default())
            .remove::<(
                WaitingMcpDoctor,
                crate::McpResolveOutcome,
                crate::ResolvedServers,
            )>();
    }
}

fn complete_sync(
    requests: Query<(Entity, &WaitingMcpSync, &crate::ResolvedServers), Without<CliOutcome>>,
    mut commands: Commands,
) {
    for (entity, sync, servers) in &requests {
        let target_path = match sync.agent {
            crate::SyncAgent::Claude => sync.home.join(".claude.json"),
            crate::SyncAgent::Codex => sync.home.join(".codex").join("config.toml"),
            crate::SyncAgent::Gemini => sync.home.join(".gemini").join("settings.json"),
            crate::SyncAgent::Vibe => sync.home.join(".vibe").join("config.toml"),
        };
        let existing =
            match String::try_from(BoundedSymlink(target_path.as_ref(), MAX_CONFIG_READ_BYTES)) {
                Ok(content) => Ok(Some(content)),
                Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
                Err(error) => Err(format!("failed to read {}: {error}", target_path.display())),
            };
        let proxy_binary = env::current_exe()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_else(|_| "vmux".to_string());
        let outcome = existing
            .and_then(|existing| {
                let sync_request = crate::Sync {
                    agent: sync.agent,
                    proxy_binary,
                    profile_name: sync.profile_name.clone(),
                    cwd: sync.cwd.clone(),
                };
                crate::SyncRenderOutput::try_from((
                    &sync_request,
                    existing.as_deref(),
                    servers.0.as_slice(),
                ))
                .map(|output| output.0)
                .map_err(|error| error.to_string())
            })
            .and_then(|rendered| {
                if sync.dry_run {
                    println!("{rendered}");
                    return Ok(0);
                }
                if let Some(parent) = target_path.parent() {
                    <()>::try_from(CreateDirectory(parent)).map_err(|error| error.to_string())?;
                }
                vmux_path::AtomicPublication::from((target_path.as_ref(), rendered.as_bytes()))
                    .result
                    .map_err(|error| error.to_string())?;
                println!("synced MCP servers to {}", target_path.display());
                Ok(0)
            });
        commands
            .entity(entity)
            .insert(CliOutcome(outcome))
            .remove::<(
                WaitingMcpSync,
                crate::McpResolveOutcome,
                crate::ResolvedServers,
            )>();
    }
}

fn complete_mutation(
    requests: Query<
        (Entity, &crate::MutationOutcome),
        (With<WaitingMcpMutation>, Without<CliOutcome>),
    >,
    mut commands: Commands,
) {
    for (entity, outcome) in &requests {
        let result = match &outcome.0 {
            Ok(message) => {
                println!("{message}");
                CliOutcome::default()
            }
            Err(error) => CliOutcome(Err(error.clone())),
        };
        commands.entity(entity).insert(result).remove::<(
            WaitingMcpMutation,
            McpCliTarget,
            crate::MutationOutcome,
        )>();
    }
}

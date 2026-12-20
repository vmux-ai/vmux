use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::CliResult;
use vmux_job::Job;

use super::{
    McpCliTarget, Stage, WaitingMcpAuth, WaitingMcpDoctor, WaitingMcpList, WaitingMcpMutation,
    WaitingMcpSync, WaitingMcpTrust,
};

#[derive(Clone)]
struct WriteSyncedConfig {
    path: std::path::PathBuf,
    bytes: Vec<u8>,
}

impl Job for WriteSyncedConfig {
    type Output = Result<(), String>;

    fn run(self) -> Self::Output {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        vmux_path::AtomicFile::write(&self.path, &self.bytes).map_err(|error| error.to_string())
    }
}

#[derive(Clone)]
struct OpenAuthUrl(String);

impl Job for OpenAuthUrl {
    type Output = ();

    fn run(self) -> Self::Output {
        #[cfg(target_os = "macos")]
        let _ = std::process::Command::new("open").arg(&self.0).status();
        #[cfg(target_os = "linux")]
        let _ = std::process::Command::new("xdg-open").arg(&self.0).status();
    }
}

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
    requests: Query<
        (Entity, &crate::McpResolveResult, &crate::McpResolvedServers),
        (With<WaitingMcpList>, Without<CliResult>),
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
            .remove::<(
                WaitingMcpList,
                crate::McpResolveResult,
                crate::McpResolvedServers,
            )>();
    }
}

fn advance_trust(
    requests: Query<(Entity, &WaitingMcpTrust, &crate::McpResolvedServers), Without<CliResult>>,
    mut commands: Commands,
) {
    for (entity, trust, servers) in &requests {
        let Some(server) = servers.0.iter().find(|server| server.id == trust.id) else {
            commands
                .entity(entity)
                .insert(CliResult(Err(format!(
                    "MCP server not found: {}",
                    trust.id
                ))))
                .remove::<(
                    WaitingMcpTrust,
                    crate::McpResolveResult,
                    crate::McpResolvedServers,
                )>();
            continue;
        };
        let (Some(repo_root), Some(digest)) = (&server.repo_root, &server.digest) else {
            println!("{} does not require workspace trust", trust.id);
            commands
                .entity(entity)
                .insert(CliResult::default())
                .remove::<(
                    WaitingMcpTrust,
                    crate::McpResolveResult,
                    crate::McpResolvedServers,
                )>();
            continue;
        };
        commands
            .entity(entity)
            .remove::<(
                WaitingMcpTrust,
                crate::McpResolveResult,
                crate::McpResolvedServers,
            )>()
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
    requests: Query<(Entity, &WaitingMcpAuth, &crate::McpResolvedServers), Without<CliResult>>,
    mut commands: Commands,
) {
    for (entity, auth, servers) in &requests {
        let outcome = crate::McpOauthFlow::for_profile(auth.profile.clone(), auth.paths.clone())
            .and_then(|flow| {
                flow.authorize_resolved(&servers.0, &auth.id, |authorize_url| {
                    println!("Open to authenticate {}: {authorize_url}", auth.id);
                    OpenAuthUrl(authorize_url.to_string()).run();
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
            .remove::<(
                WaitingMcpAuth,
                crate::McpResolveResult,
                crate::McpResolvedServers,
            )>();
    }
}

fn complete_doctor(
    requests: Query<
        (
            Entity,
            &WaitingMcpDoctor,
            &crate::McpResolveResult,
            &crate::McpResolvedServers,
        ),
        Without<CliResult>,
    >,
    mut commands: Commands,
) {
    for (entity, doctor, result, servers) in &requests {
        let oauth =
            crate::McpOauthFlow::for_profile(doctor.profile.clone(), doctor.paths.clone()).ok();
        let report = crate::McpDoctor::new(&doctor.home).report(
            &servers.0,
            &result.diagnostics,
            oauth.as_ref(),
        );
        for line in report {
            println!("{line}");
        }
        commands
            .entity(entity)
            .insert(CliResult::default())
            .remove::<(
                WaitingMcpDoctor,
                crate::McpResolveResult,
                crate::McpResolvedServers,
            )>();
    }
}

fn complete_sync(
    requests: Query<(Entity, &WaitingMcpSync, &crate::McpResolvedServers), Without<CliResult>>,
    mut commands: Commands,
) {
    for (entity, sync, servers) in &requests {
        let target_path = sync.agent.config_path(&sync.home);
        let existing = match vmux_tool::io::LocalFs::read_bounded_regular_to_string(
            &target_path,
            vmux_tool::io::LocalFs::MAX_CONFIG_READ_BYTES,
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
                crate::McpSync::new(
                    sync.agent,
                    proxy_binary,
                    &sync.profile_name,
                    sync.cwd.clone(),
                )
                .render(existing.as_deref(), &servers.0)
            })
            .and_then(|rendered| {
                if sync.dry_run {
                    println!("{rendered}");
                    return Ok(0);
                }
                WriteSyncedConfig {
                    path: target_path.clone(),
                    bytes: rendered.into_bytes(),
                }
                .run()?;
                println!("synced MCP servers to {}", target_path.display());
                Ok(0)
            });
        commands
            .entity(entity)
            .insert(CliResult(outcome))
            .remove::<(
                WaitingMcpSync,
                crate::McpResolveResult,
                crate::McpResolvedServers,
            )>();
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

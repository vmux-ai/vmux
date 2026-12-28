use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use sha2::{Digest, Sha256};
use vmux_ecs::{OperationBundle, OperationRetained, OperationState};
use vmux_os::installer::store::{PackageDir, PackageStore, Receipt};

use super::{
    Binary, Checked, File, Finished, InstalledLaunch, InstalledPhase, Node, Probe, Selected, Uv,
};
use crate::host::acp::installer::ResolvedAgent;
use crate::host::acp::package::jobs::Exists;

pub(super) struct ResolvePlugin;

impl Plugin for ResolvePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (binary, node, uv).in_set(InstalledPhase::Resolve));
    }
}

fn binary(
    probes: Populated<
        (Entity, &Checked, &Selected, &Receipt, &OperationState),
        (
            With<Probe>,
            With<Binary>,
            Without<InstalledLaunch>,
            Without<Finished>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, probe_source, selected, receipt, state) in &probes {
        let agent = &selected.0;
        if *state != OperationState::Running {
            continue;
        }
        let Some(target) = agent.distribution.binary_for_host() else {
            commands.entity(entity).insert(Finished);
            continue;
        };
        let Some(digest) = &target.sha256 else {
            commands.entity(entity).insert(Finished);
            continue;
        };
        let mut identity = Sha256::new();
        for value in [agent.id.as_str(), target.archive.as_str(), digest.as_ref()] {
            identity.update((value.len() as u64).to_le_bytes());
            identity.update(value.as_bytes());
        }
        let expected = format!("acp:{}:binary-v3:{:x}", agent.id, identity.finalize());
        if receipt.source_id != expected {
            commands.entity(entity).insert(Finished);
            continue;
        }
        let store = PackageStore::from(probe_source.path.clone());
        let path = match target.command_path(
            &PackageDir::from((&store, &receipt.name)).0,
            target.archive_filename(),
        ) {
            Ok(path) => path,
            Err(_) => {
                commands.entity(entity).insert(Finished);
                continue;
            }
        };
        commands.entity(entity).insert(InstalledLaunch {
            agent: ResolvedAgent {
                command: path.to_string_lossy().into_owned(),
                args: target.args.clone(),
                env: target
                    .env
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect(),
                path_prepend: None,
                package_added: false,
            },
            npmrc: None,
        });
        commands.spawn((
            Name::new("Installed ACP executable"),
            File,
            ChildOf(entity),
            OperationBundle::try_new("acp.installed.file")
                .unwrap()
                .running(),
            OperationRetained,
            Exists { path },
        ));
    }
}

fn node(
    probes: Populated<
        (Entity, &Checked, &Selected, &Receipt, &OperationState),
        (
            With<Probe>,
            With<Node>,
            Without<InstalledLaunch>,
            Without<Finished>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, probe_source, selected, receipt, state) in &probes {
        let agent = &selected.0;
        if *state != OperationState::Running {
            continue;
        }
        let target = match (std::env::consts::OS, std::env::consts::ARCH) {
            ("macos", "aarch64") => "darwin-arm64",
            ("macos", "x86_64") => "darwin-x64",
            ("linux", "aarch64") => "linux-arm64",
            ("linux", "x86_64") => "linux-x64",
            _ => {
                commands.entity(entity).insert(Finished);
                continue;
            }
        };
        let Some(distribution) = &agent.distribution.npx else {
            commands.entity(entity).insert(Finished);
            continue;
        };
        let directory = probe_source
            .path
            .join("packages/node")
            .join(format!("node-v22.24.0-{target}"));
        let npmrc = probe_source.path.join("npmrc");
        commands.entity(entity).insert(InstalledLaunch {
            agent: ResolvedAgent::npx(distribution, receipt.version.as_deref(), &directory, &npmrc),
            npmrc: Some(npmrc),
        });
        for path in [
            directory.join("bin/node"),
            directory.join("lib/node_modules/npm/bin/npx-cli.js"),
        ] {
            commands.spawn((
                Name::new("Installed ACP executable"),
                File,
                ChildOf(entity),
                OperationBundle::try_new("acp.installed.file")
                    .unwrap()
                    .running(),
                OperationRetained,
                Exists { path },
            ));
        }
    }
}

fn uv(
    probes: Populated<
        (Entity, &Checked, &Selected, &Receipt, &OperationState),
        (
            With<Probe>,
            With<Uv>,
            Without<InstalledLaunch>,
            Without<Finished>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, probe_source, selected, receipt, state) in &probes {
        let agent = &selected.0;
        if *state != OperationState::Running {
            continue;
        }
        let target = match (std::env::consts::OS, std::env::consts::ARCH) {
            ("macos", "aarch64") => "aarch64-apple-darwin",
            ("macos", "x86_64") => "x86_64-apple-darwin",
            ("linux", "aarch64") => "aarch64-unknown-linux-gnu",
            ("linux", "x86_64") => "x86_64-unknown-linux-gnu",
            _ => {
                commands.entity(entity).insert(Finished);
                continue;
            }
        };
        let Some(distribution) = &agent.distribution.uvx else {
            commands.entity(entity).insert(Finished);
            continue;
        };
        let directory = probe_source
            .path
            .join("packages/uv")
            .join(format!("uv-{target}"));
        let path = directory.join("uvx");
        let mut args = vec![distribution.spec(receipt.version.as_deref())];
        args.extend(distribution.args.iter().cloned());
        commands.entity(entity).insert(InstalledLaunch {
            agent: ResolvedAgent {
                command: path.to_string_lossy().into_owned(),
                args,
                env: distribution
                    .env
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect(),
                path_prepend: Some(directory.to_string_lossy().into_owned()),
                package_added: false,
            },
            npmrc: None,
        });
        commands.spawn((
            Name::new("Installed ACP executable"),
            File,
            ChildOf(entity),
            OperationBundle::try_new("acp.installed.file")
                .unwrap()
                .running(),
            OperationRetained,
            Exists { path },
        ));
    }
}

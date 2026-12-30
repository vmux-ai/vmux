use std::collections::BTreeSet;
use std::env::consts;
use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use sha2::{Digest, Sha256};
use vmux_ecs::OperationState;
use vmux_os::installer::archive::ArchiveKind;
use vmux_os::installer::package_path::{PackageName, PackagePath};
use vmux_os::installer::store::{PackageDir, PackageLayout, Receipt};

use super::{
    AgentReceipt, Binary, CleanupFailure, Lease, Node, NpmConfig, PendingInstall, PendingRemoval,
    Plan, PreparationPhase, Prepared, RetriedCleanup, Scopes, StagingFor, Uv,
};
use crate::host::acp::InstallState;
use crate::host::acp::installer::{CommandBasename, ResolvedAgent};
use crate::host::acp::registry::{BinaryTarget, PackageDist, Runtime};

pub(super) struct PlanPlugin;

impl Plugin for PlanPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Phase::Select, Phase::Build, Phase::Lease)
                .chain()
                .in_set(PreparationPhase::Plan),
        )
        .add_systems(Update, select.in_set(Phase::Select))
        .add_systems(Update, (binary, node, uv).in_set(Phase::Build))
        .add_systems(
            Update,
            (scopes, retry_staging, lease).chain().in_set(Phase::Lease),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Select,
    Build,
    Lease,
}

fn select(
    requests: Populated<
        (Entity, &PendingInstall, &OperationState),
        (
            Without<Plan>,
            Without<Binary>,
            Without<Node>,
            Without<Uv>,
            Without<Prepared>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, request, state) in &requests {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let mut entity = commands.entity(entity);
        entity.insert(InstallState {
            pct: None,
            message: vmux_i18n::translate("agent-preparing"),
        });
        match request.agent.distribution.preferred_runtime() {
            Runtime::None => {
                entity.insert(Binary);
            }
            Runtime::Node => {
                entity.insert(Node);
            }
            Runtime::Uv => {
                entity.insert(Uv);
            }
        }
    }
}

fn binary(
    requests: Populated<
        (Entity, &PendingInstall),
        (With<Binary>, Without<Plan>, Without<Prepared>),
    >,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        let Some(target) = Option::<&BinaryTarget>::from(&request.agent.distribution) else {
            commands.entity(entity).insert((
                OperationState::Failed,
                Prepared(Err(format!(
                    "no binary distribution for this platform: {}",
                    request.agent.id
                ))),
            ));
            continue;
        };
        let Some(digest) = &target.sha256 else {
            commands.entity(entity).insert((
                OperationState::Failed,
                Prepared(Err(format!(
                    "ACP registry has no SHA-256 digest for {}",
                    request.agent.id
                ))),
            ));
            continue;
        };
        let name =
            PackageName::try_from(request.agent.id.as_str()).map_err(|error| error.to_string());
        let filename = <&str>::from(target).to_string();
        let validated = name.and_then(|name| {
            PackageName::try_from(filename.as_str()).map_err(|error| error.to_string())?;
            let package_dir = PackageDir::from((&request.store, &name)).0;
            let command = PathBuf::from(
                ResolvedAgent::try_from((target, package_dir.as_path(), filename.as_str()))?
                    .command,
            );
            let relative = command
                .strip_prefix(&package_dir)
                .map_err(|error| error.to_string())?;
            let expected = PackagePath::try_from(relative.to_string_lossy().as_ref())
                .map_err(|error| error.to_string())?;
            Ok((name, command, expected))
        });
        let (name, command, expected) = match validated {
            Ok(value) => value,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert((OperationState::Failed, Prepared(Err(error))));
                continue;
            }
        };
        let mut identity = Sha256::new();
        for value in [
            request.agent.id.as_str(),
            target.archive.as_str(),
            digest.as_ref(),
        ] {
            identity.update((value.len() as u64).to_le_bytes());
            identity.update(value.as_bytes());
        }
        commands.entity(entity).insert(Plan {
            name: name.clone(),
            url: target.archive.clone(),
            checksum_url: None,
            digest: Some(digest.clone()),
            kind: ArchiveKind::from(filename.as_str()),
            filename,
            command: CommandBasename::from(target).0.to_string(),
            expected: vec![expected],
            receipt: Receipt {
                name,
                version: request.agent.version.clone(),
                source_id: format!(
                    "acp:{}:binary-v3:{:x}",
                    request.agent.id,
                    identity.finalize()
                ),
                bin: Default::default(),
            },
            launch: ResolvedAgent {
                command: command.to_string_lossy().into_owned(),
                args: target.args.clone(),
                env: target
                    .env
                    .iter()
                    .map(|(name, value)| (name.clone(), value.clone()))
                    .collect(),
                path_prepend: None,
                package_added: false,
            },
        });
    }
}

fn node(
    requests: Populated<(Entity, &PendingInstall), (With<Node>, Without<Plan>, Without<Prepared>)>,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        let target = match (consts::OS, consts::ARCH) {
            ("macos", "aarch64") => "darwin-arm64",
            ("macos", "x86_64") => "darwin-x64",
            ("linux", "aarch64") => "linux-arm64",
            ("linux", "x86_64") => "linux-x64",
            _ => {
                commands.entity(entity).insert((
                    OperationState::Failed,
                    Prepared(Err("managed Node not supported on this platform".into())),
                ));
                continue;
            }
        };
        let Some(distribution) = &request.agent.distribution.npx else {
            continue;
        };
        let dirname = format!("node-v22.24.0-{target}");
        let filename = format!("{dirname}.tar.gz");
        let url = format!("https://nodejs.org/dist/v22.24.0/{filename}");
        let (name, agent, expected) = match (
            PackageName::try_from("node"),
            PackageName::try_from(request.agent.id.as_str()),
            PackagePath::try_from(format!("{dirname}/bin/node").as_str()),
            PackagePath::try_from(
                format!("{dirname}/lib/node_modules/npm/bin/npx-cli.js").as_str(),
            ),
        ) {
            (Ok(name), Ok(agent), Ok(node_bin), Ok(npx_cli)) => {
                (name, agent, vec![node_bin, npx_cli])
            }
            (Err(error), _, _, _)
            | (_, Err(error), _, _)
            | (_, _, Err(error), _)
            | (_, _, _, Err(error)) => {
                commands
                    .entity(entity)
                    .insert((OperationState::Failed, Prepared(Err(error.to_string()))));
                continue;
            }
        };
        let directory = PackageDir::from((&request.store, &name)).0.join(&dirname);
        let npmrc = request.store.root.join("npmrc");
        commands.entity(entity).insert((
            Plan {
                name: name.clone(),
                url: url.clone(),
                checksum_url: Some("https://nodejs.org/dist/v22.24.0/SHASUMS256.txt".into()),
                digest: None,
                filename,
                kind: ArchiveKind::TarGz,
                command: dirname.clone(),
                expected,
                receipt: Receipt {
                    name,
                    version: Some("22.24.0".into()),
                    source_id: url,
                    bin: Default::default(),
                },
                launch: ResolvedAgent::from((
                    distribution,
                    request.version.as_deref(),
                    directory.as_path(),
                    npmrc.as_path(),
                )),
            },
            AgentReceipt(Receipt {
                name: agent,
                version: request
                    .version
                    .clone()
                    .or_else(|| request.agent.version.clone()),
                source_id: format!("acp:{}", request.agent.id),
                bin: Default::default(),
            }),
            NpmConfig(npmrc),
        ));
    }
}

impl From<(&PackageDist, Option<&str>, &Path, &Path)> for ResolvedAgent {
    fn from(
        (distribution, version, directory, npmrc): (&PackageDist, Option<&str>, &Path, &Path),
    ) -> Self {
        let mut args = vec![
            directory
                .join("lib/node_modules/npm/bin/npx-cli.js")
                .to_string_lossy()
                .into_owned(),
            format!("--userconfig={}", npmrc.display()),
            "--registry=https://registry.npmjs.org/".into(),
            "--ignore-scripts=false".into(),
            "-y".into(),
            PackageDist::from((distribution, version)).package,
        ];
        args.extend(distribution.args.iter().cloned());
        let mut env: Vec<_> = distribution
            .env
            .iter()
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        env.extend([
            (
                "NPM_CONFIG_USERCONFIG".into(),
                npmrc.to_string_lossy().into_owned(),
            ),
            (
                "NPM_CONFIG_REGISTRY".into(),
                "https://registry.npmjs.org/".into(),
            ),
            ("NPM_CONFIG_IGNORE_SCRIPTS".into(), "false".into()),
        ]);
        Self {
            command: directory.join("bin/node").to_string_lossy().into_owned(),
            args,
            env,
            path_prepend: Some(directory.join("bin").to_string_lossy().into_owned()),
            package_added: false,
        }
    }
}

fn uv(
    requests: Populated<(Entity, &PendingInstall), (With<Uv>, Without<Plan>, Without<Prepared>)>,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        let target = match (consts::OS, consts::ARCH) {
            ("macos", "aarch64") => "aarch64-apple-darwin",
            ("macos", "x86_64") => "x86_64-apple-darwin",
            ("linux", "aarch64") => "aarch64-unknown-linux-gnu",
            ("linux", "x86_64") => "x86_64-unknown-linux-gnu",
            _ => {
                commands.entity(entity).insert((
                    OperationState::Failed,
                    Prepared(Err("managed uv not supported on this platform".into())),
                ));
                continue;
            }
        };
        let Some(distribution) = &request.agent.distribution.uvx else {
            continue;
        };
        let dirname = format!("uv-{target}");
        let filename = format!("{dirname}.tar.gz");
        let url = format!("https://github.com/astral-sh/uv/releases/download/0.5.11/{filename}");
        let (name, agent, expected) = match (
            PackageName::try_from("uv"),
            PackageName::try_from(request.agent.id.as_str()),
            PackagePath::try_from(format!("{dirname}/uvx").as_str()),
            PackagePath::try_from(format!("{dirname}/uv").as_str()),
        ) {
            (Ok(name), Ok(agent), Ok(uvx), Ok(uv)) => (name, agent, vec![uvx, uv]),
            (Err(error), _, _, _)
            | (_, Err(error), _, _)
            | (_, _, Err(error), _)
            | (_, _, _, Err(error)) => {
                commands
                    .entity(entity)
                    .insert((OperationState::Failed, Prepared(Err(error.to_string()))));
                continue;
            }
        };
        let directory = PackageDir::from((&request.store, &name)).0.join(&dirname);
        let mut args = vec![PackageDist::from((distribution, request.version.as_deref())).package];
        args.extend(distribution.args.iter().cloned());
        commands.entity(entity).insert((
            Plan {
                name: name.clone(),
                url: url.clone(),
                checksum_url: Some(format!("{url}.sha256")),
                digest: None,
                filename,
                kind: ArchiveKind::TarGz,
                command: dirname.clone(),
                expected,
                receipt: Receipt {
                    name,
                    version: Some("0.5.11".into()),
                    source_id: url,
                    bin: Default::default(),
                },
                launch: ResolvedAgent {
                    command: directory.join("uvx").to_string_lossy().into_owned(),
                    args,
                    env: distribution
                        .env
                        .iter()
                        .map(|(name, value)| (name.clone(), value.clone()))
                        .collect(),
                    path_prepend: Some(directory.to_string_lossy().into_owned()),
                    package_added: false,
                },
            },
            AgentReceipt(Receipt {
                name: agent,
                version: request
                    .version
                    .clone()
                    .or_else(|| request.agent.version.clone()),
                source_id: format!("acp:{}", request.agent.id),
                bin: Default::default(),
            }),
        ));
    }
}

fn scopes(
    installs: Query<(Entity, &PendingInstall, &Plan), Without<Scopes>>,
    removals: Query<(Entity, &PendingRemoval), Without<Scopes>>,
    mut commands: Commands,
) {
    for (entity, request, plan) in &installs {
        let agent = match PackageName::try_from(request.agent.id.as_str()) {
            Ok(name) => name,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert((OperationState::Failed, Prepared(Err(error.to_string()))));
                continue;
            }
        };
        let mut paths = vec![PackageDir::from((&request.store, &plan.name)).0];
        let agent = PackageDir::from((&request.store, &agent)).0;
        if !paths.contains(&agent) {
            paths.push(agent);
        }
        commands.entity(entity).insert(Scopes(paths));
    }
    for (entity, request) in &removals {
        commands.entity(entity).insert(Scopes(vec![
            PackageLayout::from(&request.store).bin_dir,
            PackageDir::from((&request.store, &request.name)).0,
        ]));
    }
}

fn retry_staging(
    staging: Query<(Entity, &StagingFor), With<CleanupFailure>>,
    owners: Query<&Lease>,
    pending: Query<(Entity, &Scopes, &OperationState), (Without<Lease>, Without<RetriedCleanup>)>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let mut retried = BTreeSet::new();
    for (entity, owner) in &staging {
        let Ok(lease) = owners.get(owner.0) else {
            continue;
        };
        for (requester, scopes, state) in &pending {
            if !matches!(state, OperationState::Pending | OperationState::Running)
                || retried.contains(&requester)
                || !scopes.0.iter().any(|scope| lease.0.contains(scope))
            {
                continue;
            }
            commands
                .entity(entity)
                .remove::<(CleanupFailure, vmux_ecs::OperationError)>()
                .insert(OperationState::Running);
            commands.entity(requester).insert(RetriedCleanup);
            retried.insert(requester);
            if let Some(wake) = &wake {
                wake.0.wake_by_ref();
            }
            break;
        }
    }
}

fn lease(
    requests: Query<(Entity, &Scopes, &OperationState), (Without<Lease>, Without<Prepared>)>,
    leases: Query<&Lease>,
    mut commands: Commands,
) {
    let mut occupied = Vec::new();
    for lease in &leases {
        occupied.extend(lease.0.iter().cloned());
    }
    for (entity, scope, state) in &requests {
        if !matches!(state, OperationState::Pending | OperationState::Running)
            || scope.0.iter().any(|path| occupied.contains(path))
        {
            continue;
        }
        occupied.extend(scope.0.iter().cloned());
        commands
            .entity(entity)
            .insert((Lease(scope.0.clone()), OperationState::Running));
    }
}

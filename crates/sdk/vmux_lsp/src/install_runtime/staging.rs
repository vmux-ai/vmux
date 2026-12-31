use super::{Activating, CleanupFailed, CleanupFor, Downloading, Released, RetriedCleanup};
use crate::activation;
use crate::install_io::{Download, Prepare, PrepareOutcome};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::collections::HashSet;
use std::path::Path;
use vmux_api::lsp::InstallPhase;
use vmux_ecs::channel::ChannelSender;
use vmux_ecs::{OperationState, OperationTarget};
use vmux_job::WorkerTaskFailed;
use vmux_os::installer::http::{Authorization, EnvAuthorizationRequest, Get, GetOutcome};
use vmux_os::installer::temporary::{
    CloseTemporary, CreateTemporary, CreateTemporaryOutcome, TemporaryDirectory, TemporaryTransfer,
};

use super::{
    Creating, InstallStage, Lease, Outcome, PendingInstall, Preparing, Progress, ReleaseMetadata,
    ReleaseUrl, Resolving, SelectedAsset, Source, Toolchain,
};
use crate::catalog::Package;
use crate::package_path::PackagePath;
use crate::purl::Purl;
use crate::store::PackageLayout;
use crate::target::PlatformTarget;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum StagingPhase {
    Admit,
    Prepare,
    Resolve,
}

pub(super) struct StagingPlugin;

impl Plugin for StagingPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                StagingPhase::Admit,
                StagingPhase::Prepare,
                StagingPhase::Resolve,
            )
                .chain()
                .in_set(InstallStage::Staging),
        )
        .add_systems(
            Update,
            (retire, retry_pending, begin)
                .chain()
                .in_set(StagingPhase::Admit),
        )
        .add_systems(
            Update,
            (created, prepared).chain().in_set(StagingPhase::Prepare),
        )
        .add_systems(
            Update,
            (metadata, release).chain().in_set(StagingPhase::Resolve),
        );
    }
}

fn retire(
    requests: Query<(Entity, &PendingInstall, Option<&Source>, &OperationState), Without<Released>>,
    packages: Query<&Package>,
    children: Query<(Entity, &OperationTarget)>,
    mut commands: Commands,
) {
    for (entity, request, source, state) in &requests {
        let current = packages.get(request.package).ok();
        let valid = current.is_some_and(|package| {
            source.is_none_or(|source| {
                package.name == source.name
                    && package.source_id == source.id
                    && package.assets == source.assets
                    && package.bin == source.bin
            })
        });
        if !valid && matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).insert(OperationState::Canceled);
        }
        if valid && matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        for (child, parent) in &children {
            if parent.entity() == entity {
                commands.entity(child).try_insert(OperationState::Canceled);
            }
        }
    }
}

fn retry_pending(
    requests: Query<
        '_,
        '_,
        (Entity, &'static PendingInstall, &'static OperationState),
        (Without<Lease>, Without<RetriedCleanup>, Without<Released>),
    >,
    leases: Query<(&Lease, Option<&Activating>)>,
    failed: Query<(), With<activation::RestoreFailed>>,
    cleanup: Query<(Entity, &CleanupFor, &TemporaryDirectory), With<CleanupFailed>>,
    mut retries: MessageWriter<activation::Retry>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    for (entity, request, state) in &requests {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let mut retried = false;
        for (lease, activation) in &leases {
            if lease.0 != request.store.root {
                continue;
            }
            if let Some(activation) = activation
                && failed.contains(activation.0)
            {
                retries.write(activation::Retry {
                    entity: activation.0,
                });
                retried = true;
            }
        }
        for (child, owner, staging) in &cleanup {
            if !leases
                .get(owner.0)
                .is_ok_and(|(lease, _)| lease.0 == request.store.root)
            {
                continue;
            }
            commands
                .entity(child)
                .remove::<CleanupFailed>()
                .insert(CloseTemporary {
                    staging: staging.clone(),
                });
            retried = true;
        }
        if retried {
            commands.entity(entity).insert(RetriedCleanup);
            if let Some(wake) = &wake {
                wake.0.wake_by_ref();
            }
        }
    }
}

fn begin(
    requests: Query<
        '_,
        '_,
        (Entity, &'static PendingInstall, &'static OperationState),
        (Without<Lease>, Without<Outcome>, Without<Released>),
    >,
    packages: Query<&Package>,
    leases: Query<&Lease>,
    mut commands: Commands,
) {
    let mut busy = HashSet::new();
    for lease in &leases {
        busy.insert(lease.0.clone());
    }
    for (entity, request, state) in &requests {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        if !busy.insert(request.store.root.clone()) {
            continue;
        }
        let Ok(package) = packages.get(request.package) else {
            continue;
        };
        let Ok(purl) = Purl::try_from(package.source_id.as_str()) else {
            commands
                .entity(entity)
                .insert((Outcome(Err("bad purl".into())), OperationState::Failed));
            continue;
        };
        let source = Source {
            name: package.name.clone(),
            id: package.source_id.clone(),
            purl,
            assets: package.assets.clone(),
            bin: package.bin.clone(),
        };
        let mut owner = commands.entity(entity);
        owner.insert((
            Lease(request.store.root.clone()),
            Progress::from((&source, InstallPhase::Resolving, None, "selecting source")),
        ));
        if source.purl.kind == "github" {
            let Ok(crate::target::SelectedAsset(asset)) = crate::target::SelectedAsset::try_from((
                PlatformTarget::default(),
                source.assets.as_slice(),
            )) else {
                owner.insert((
                    Outcome(Err("no prebuilt asset for this platform".into())),
                    OperationState::Failed,
                ));
                continue;
            };
            let asset = asset.clone();
            let binary = asset
                .bin
                .clone()
                .unwrap_or_else(|| PackagePath::from(&package.name));
            owner.insert(SelectedAsset { asset, binary });
        } else if <&'static str>::try_from(&source.purl).is_ok() {
            owner.insert(Toolchain);
        } else {
            owner.insert((
                Outcome(Err(format!(
                    "install source '{}' not yet supported",
                    source.purl.kind
                ))),
                OperationState::Failed,
            ));
            continue;
        }
        owner.insert((
            source,
            Creating,
            OperationState::Running,
            TemporaryTransfer::default(),
            CreateTemporary {
                root: PackageLayout::from(&request.store).staging_dir,
            },
        ));
    }
}

fn created(
    requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static TemporaryTransfer,
            Option<&'static CreateTemporaryOutcome>,
            Option<&'static WorkerTaskFailed<CreateTemporaryOutcome>>,
            &'static OperationState,
        ),
        (
            With<Creating>,
            Or<(
                With<CreateTemporaryOutcome>,
                With<WorkerTaskFailed<CreateTemporaryOutcome>>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, transfer, outcome, failed, state) in &requests {
        commands.entity(entity).remove::<(
            Creating,
            CreateTemporaryOutcome,
            WorkerTaskFailed<CreateTemporaryOutcome>,
        )>();
        if let Some(staging) = transfer.receiver.try_recv() {
            if *state == OperationState::Running {
                commands.entity(entity).insert((
                    Preparing,
                    Prepare {
                        staging: staging.clone(),
                    },
                ));
            }
            commands.entity(entity).insert(staging);
        }
        commands.entity(entity).remove::<TemporaryTransfer>();
        if *state != OperationState::Running {
            continue;
        }
        if let Some(CreateTemporaryOutcome(Err(error))) = outcome {
            commands
                .entity(entity)
                .insert((Outcome(Err(error.clone())), OperationState::Failed));
        } else if let Some(failed) = failed {
            commands.entity(entity).insert((
                Outcome(Err(failed.error.to_string())),
                OperationState::Failed,
            ));
        }
    }
}

fn prepared(
    requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Source,
            Option<&'static PrepareOutcome>,
            Option<&'static WorkerTaskFailed<PrepareOutcome>>,
            &'static OperationState,
            Has<Toolchain>,
        ),
        (
            With<Preparing>,
            Or<(With<PrepareOutcome>, With<WorkerTaskFailed<PrepareOutcome>>)>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, source, outcome, failed, state, toolchain) in &requests {
        commands
            .entity(entity)
            .remove::<(Preparing, PrepareOutcome, WorkerTaskFailed<PrepareOutcome>)>();
        if *state != OperationState::Running {
            continue;
        }
        if let Some(PrepareOutcome(Err(error))) = outcome {
            commands
                .entity(entity)
                .insert((Outcome(Err(error.clone())), OperationState::Failed));
            continue;
        }
        if let Some(failed) = failed {
            commands.entity(entity).insert((
                Outcome(Err(failed.error.to_string())),
                OperationState::Failed,
            ));
            continue;
        }
        if toolchain {
            continue;
        }
        let url = match ReleaseUrl::try_from(source) {
            Ok(url) => url.0,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert((Outcome(Err(error)), OperationState::Failed));
                continue;
            }
        };
        let authorization = Option::<Authorization>::try_from(EnvAuthorizationRequest {
            variable: "GITHUB_TOKEN",
            origin: "https://api.github.com",
        })
        .expect("GitHub API origin is valid");
        commands.entity(entity).insert((
            Resolving,
            Get {
                url,
                limit: 8 * 1024 * 1024,
                authorization,
            },
        ));
    }
}

fn metadata(
    requests: Query<
        '_,
        '_,
        (
            Entity,
            Option<&'static GetOutcome>,
            Option<&'static WorkerTaskFailed<GetOutcome>>,
            &'static OperationState,
        ),
        (
            With<Resolving>,
            Or<(With<GetOutcome>, With<WorkerTaskFailed<GetOutcome>>)>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, outcome, failed, state) in &requests {
        commands
            .entity(entity)
            .remove::<(GetOutcome, WorkerTaskFailed<GetOutcome>)>();
        if *state != OperationState::Running {
            continue;
        }
        let bytes = match (outcome, failed) {
            (Some(GetOutcome(Ok(bytes))), _) => &bytes.0,
            (Some(GetOutcome(Err(error))), _) => {
                commands
                    .entity(entity)
                    .insert((Outcome(Err(error.clone())), OperationState::Failed));
                continue;
            }
            (None, Some(failed)) => {
                commands.entity(entity).insert((
                    Outcome(Err(failed.error.to_string())),
                    OperationState::Failed,
                ));
                continue;
            }
            (None, None) => continue,
        };
        let Some(bytes) = bytes else {
            commands.entity(entity).insert((
                Outcome(Err("GitHub release metadata missing".into())),
                OperationState::Failed,
            ));
            continue;
        };
        match serde_json::from_slice::<ReleaseMetadata>(bytes) {
            Ok(metadata) => {
                commands.entity(entity).insert(metadata);
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert((Outcome(Err(error.to_string())), OperationState::Failed));
            }
        }
    }
}

fn release(
    requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Source,
            &'static SelectedAsset,
            &'static TemporaryDirectory,
            &'static ReleaseMetadata,
            &'static OperationState,
        ),
        With<Resolving>,
    >,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    for (entity, source, selected, staging, metadata, state) in &requests {
        commands
            .entity(entity)
            .remove::<(Resolving, ReleaseMetadata)>();
        if *state != OperationState::Running {
            continue;
        }
        let mut matched = None;
        for asset in &metadata.assets {
            if asset.name == selected.asset.file.as_ref() {
                matched = Some(asset);
                break;
            }
        }
        let Some(asset) = matched else {
            commands.entity(entity).insert((
                Outcome(Err("GitHub release asset not found".into())),
                OperationState::Failed,
            ));
            continue;
        };
        let artifact = match crate::download::RemoteArtifact::try_from(asset) {
            Ok(artifact) => artifact,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert((Outcome(Err(error)), OperationState::Failed));
                continue;
            }
        };
        if selected
            .asset
            .sha256
            .as_ref()
            .is_some_and(|expected| expected != &artifact.sha256)
        {
            commands.entity(entity).insert((
                Outcome(Err("catalog and GitHub asset digests disagree".into())),
                OperationState::Failed,
            ));
            continue;
        }
        let (progress, updates) = ChannelSender::bounded(16);
        commands.entity(entity).insert((
            Progress::from((
                source,
                InstallPhase::Downloading,
                Some(0),
                artifact.url.as_str(),
            )),
            Downloading(updates),
            Download {
                artifact,
                staging: staging.clone(),
                relative: AsRef::<Path>::as_ref(&selected.asset.file).to_path_buf(),
                progress,
                wake: wake.as_ref().map(|wake| wake.0.clone()),
            },
        ));
    }
}

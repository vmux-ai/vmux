use std::fmt::Write;
use std::io::{Cursor, Read};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use sha2::{Digest, Sha256};
use vmux_ecs::{Operation, OperationState};
use vmux_job::{
    BlockingRuntime, BlockingTaskPlugin, BlockingTaskRunning, BlockingTaskSpawned, CancelToken,
    JobSet, JobWake, Lane,
};

use super::package_path::Sha256Digest;

pub(super) struct CatalogArchivePlugin;

impl Plugin for CatalogArchivePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(BlockingTaskPlugin::<DecodeArchiveOutcome>::default())
            .add_systems(Update, submit_decode.in_set(JobSet::Submit));
    }
}

#[derive(Component, Clone)]
pub(super) struct DecodeArchive {
    pub(super) bytes: Vec<u8>,
    pub(super) sha256: Sha256Digest,
}

#[derive(Component)]
pub(super) struct DecodeArchiveOutcome(pub(super) Result<RegistryBytes, String>);

pub(super) struct RegistryBytes(pub(super) Vec<u8>);

fn submit_decode(
    pending: Query<
        (Entity, &DecodeArchive, &OperationState),
        (
            With<Operation>,
            Without<BlockingTaskRunning<DecodeArchiveOutcome>>,
        ),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let bytes = request.bytes.clone();
        let sha256 = request.sha256.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |cancel: CancelToken| {
                let result = (|| -> Result<RegistryBytes, String> {
                    if cancel.is_canceled() {
                        return Err("registry archive decode canceled".into());
                    }
                    if bytes.len() > 32 * 1024 * 1024 {
                        return Err("registry archive exceeds 33554432 bytes".into());
                    }
                    let digest = Sha256::digest(&bytes);
                    let mut hex = String::with_capacity(64);
                    for byte in digest {
                        let _ = write!(&mut hex, "{byte:02x}");
                    }
                    if hex != sha256.as_ref() {
                        return Err("registry archive checksum mismatch".into());
                    }
                    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
                        .map_err(|error| error.to_string())?;
                    let mut entry = archive
                        .by_name("registry.json")
                        .map_err(|error| error.to_string())?;
                    if entry.size() > 32 * 1024 * 1024 {
                        return Err("registry document exceeds 33554432 bytes".into());
                    }
                    let mut output = Vec::new();
                    let mut buffer = [0; 65536];
                    loop {
                        if cancel.is_canceled() {
                            return Err("registry archive decode canceled".into());
                        }
                        let read = entry.read(&mut buffer).map_err(|error| error.to_string())?;
                        if read == 0 {
                            break;
                        }
                        if output.len().saturating_add(read) > 32 * 1024 * 1024 {
                            return Err("registry document exceeds 33554432 bytes".into());
                        }
                        output.extend_from_slice(&buffer[..read]);
                    }
                    Ok(RegistryBytes(output))
                })();
                DecodeArchiveOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<DecodeArchive>()
                .try_insert(OperationState::Running);
        }
    }
}

use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::media::MediaKind;
use vmux_api::protocol::SharedResponse;
use vmux_api::session::RemoteMediaEntry;
use vmux_ecs::{EntityTarget, OperationTarget, Uuid};
use vmux_path::DirectoryEntries;

use super::files::{Directory, DirectoryBatch, FileFacts, Home};
use super::{
    BatchIo, CollectPhase, DirectoryIo, DirectoryLease, Media, MediaCandidate, MediaFileIo,
    MediaPhase, SubmitPhase,
};
use crate::remote::{Live, Response, Waiting};
use crate::service::runtime::AcpService;
use crate::service::task::{Accepted, Joined, JoinedResult, Loan, Output, RemoteBlockingTask};

pub(super) struct BrowsePlugin;

impl Plugin for BrowsePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (collect_file, collect_directory, collect_batch)
                .chain()
                .in_set(CollectPhase::Browse),
        )
        .add_systems(
            Update,
            (submit_file, submit_directory, submit_batch)
                .chain()
                .in_set(SubmitPhase::Browse),
        );
    }
}

fn submit_file(
    media: Populated<
        (
            Entity,
            &Media,
            &Home,
            &EntityTarget<AcpService>,
            &Uuid,
            &Loan,
        ),
        (Without<Waiting>, Without<Response>),
    >,
    mut commands: Commands,
) {
    for (entity, media, home, owner, uuid, loan) in &media {
        let path = match media.phase {
            MediaPhase::Candidate => PathBuf::from(MediaCandidate(media, &home.raw)),
            MediaPhase::Directory => {
                let Some(directory) = media.directory.clone() else {
                    commands
                        .entity(entity)
                        .insert(Response(SharedResponse::Media(Vec::new())));
                    continue;
                };
                directory
            }
            _ => continue,
        };
        let native = commands
            .spawn((
                RemoteBlockingTask::from((
                    loan,
                    Accepted {
                        owner: vmux_ecs::EntityTargetOps(*owner).entity(),
                        uuid: uuid.clone(),
                    },
                    move || FileFacts::from(path),
                )),
                OperationTarget::new(entity),
            ))
            .id();
        commands.entity(native).insert(MediaFileIo);
        commands.entity(entity).insert(Waiting(native));
    }
}

fn collect_file(
    mut tasks: Populated<
        (
            Entity,
            &mut Output<FileFacts>,
            &Joined,
            &Accepted,
            Option<&OperationTarget>,
        ),
        With<MediaFileIo>,
    >,
    mut media: Query<(&mut Media, &Home)>,
    mut live: Live,
) {
    for (entity, mut output, joined, accepted, target) in &mut tasks {
        if let Some(target) = live.accepts(entity, accepted, target) {
            live.commands.entity(target).remove::<Waiting>();
            let mut valid = false;
            if let Ok(facts) = JoinedResult::from((&mut *output, joined)).0
                && let Ok((mut media, home)) = media.get_mut(target)
            {
                let is_directory = media.query.is_empty()
                    || media.query.ends_with('/')
                    || facts.metadata.as_ref().is_some_and(Metadata::is_dir);
                if matches!(media.phase, MediaPhase::Candidate) && !is_directory {
                    media.directory = Some(
                        facts
                            .requested
                            .parent()
                            .map(Path::to_path_buf)
                            .unwrap_or_else(|| home.raw.clone()),
                    );
                    media.filter = facts
                        .requested
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or_default()
                        .to_ascii_lowercase();
                    media.phase = MediaPhase::Directory;
                    valid = true;
                } else if let Some(directory) = facts.canonical
                    && directory.starts_with(&home.canonical)
                {
                    media.directory = Some(directory);
                    media.phase = MediaPhase::Open;
                    valid = true;
                }
            }
            if !valid {
                live.commands
                    .entity(target)
                    .insert(Response(SharedResponse::Media(Vec::new())));
            }
        } else {
            live.fail_stale(entity, accepted, target);
        }
        live.commands.entity(entity).despawn();
    }
}

fn submit_directory(
    media: Populated<
        (Entity, &Media, &EntityTarget<AcpService>, &Uuid, &Loan),
        (Without<Waiting>, Without<Response>),
    >,
    mut commands: Commands,
) {
    for (entity, media, owner, uuid, loan) in &media {
        if !matches!(media.phase, MediaPhase::Open) {
            continue;
        }
        let Some(directory) = media.directory.clone() else {
            commands
                .entity(entity)
                .insert(Response(SharedResponse::Media(Vec::new())));
            continue;
        };
        let native = commands
            .spawn((
                RemoteBlockingTask::from((
                    loan,
                    Accepted {
                        owner: vmux_ecs::EntityTargetOps(*owner).entity(),
                        uuid: uuid.clone(),
                    },
                    move || -> Result<Directory, String> {
                        let path = directory
                            .canonicalize()
                            .map_err(|error| error.to_string())?;
                        let entries = DirectoryEntries::try_from(path.as_path())
                            .map_err(|error| error.to_string())?
                            .0;
                        Ok(Directory::from((path, entries)))
                    },
                )),
                OperationTarget::new(entity),
            ))
            .id();
        commands.entity(native).insert(DirectoryIo);
        commands.entity(entity).insert(Waiting(native));
    }
}

fn collect_directory(
    mut tasks: Populated<
        (
            Entity,
            &mut Output<Result<Directory, String>>,
            &Joined,
            &Accepted,
            Option<&OperationTarget>,
        ),
        With<DirectoryIo>,
    >,
    mut media: Query<(&mut Media, &Home)>,
    mut live: Live,
) {
    for (entity, mut output, joined, accepted, target) in &mut tasks {
        if let Some(target) = live.accepts(entity, accepted, target) {
            live.commands.entity(target).remove::<Waiting>();
            let mut valid = false;
            if let Ok(Ok(directory)) = JoinedResult::from((&mut *output, joined)).0
                && let Ok((mut media, home)) = media.get_mut(target)
                && directory.path.starts_with(&home.canonical)
            {
                media.phase = MediaPhase::Read;
                live.commands
                    .entity(target)
                    .insert(DirectoryLease(Arc::new(directory)));
                valid = true;
            }
            if !valid {
                live.commands
                    .entity(target)
                    .insert(Response(SharedResponse::Media(Vec::new())));
            }
        } else {
            live.fail_stale(entity, accepted, target);
        }
        live.commands.entity(entity).despawn();
    }
}

fn submit_batch(
    media: Populated<
        (
            Entity,
            &Media,
            &DirectoryLease,
            &EntityTarget<AcpService>,
            &Uuid,
            &Loan,
        ),
        (Without<Waiting>, Without<Response>),
    >,
    mut commands: Commands,
) {
    for (entity, media, directory, owner, uuid, loan) in &media {
        if !matches!(media.phase, MediaPhase::Read) {
            continue;
        }
        let directory = directory.0.clone();
        let native = commands
            .spawn((
                RemoteBlockingTask::from((
                    loan,
                    Accepted {
                        owner: vmux_ecs::EntityTargetOps(*owner).entity(),
                        uuid: uuid.clone(),
                    },
                    move || DirectoryBatch::try_from((directory.as_ref(), 256)),
                )),
                OperationTarget::new(entity),
            ))
            .id();
        commands.entity(native).insert(BatchIo);
        commands.entity(entity).insert(Waiting(native));
    }
}

fn collect_batch(
    mut tasks: Populated<
        (
            Entity,
            &mut Output<Result<DirectoryBatch, String>>,
            &Joined,
            &Accepted,
            Option<&OperationTarget>,
        ),
        With<BatchIo>,
    >,
    mut media: Query<(&mut Media, &Home)>,
    mut live: Live,
) {
    for (entity, mut output, joined, accepted, target) in &mut tasks {
        if let Some(target) = live.accepts(entity, accepted, target) {
            live.commands.entity(target).remove::<Waiting>();
            if let Ok(Ok(batch)) = JoinedResult::from((&mut *output, joined)).0
                && let Ok((mut media, home)) = media.get_mut(target)
            {
                for entry in batch.entries {
                    if entry.name.starts_with('.')
                        || (!media.filter.is_empty()
                            && !entry.name.to_ascii_lowercase().contains(&media.filter))
                    {
                        continue;
                    }
                    let Some(kind) = entry.file_type else {
                        continue;
                    };
                    let is_dir = kind.is_dir();
                    let mime_type = if is_dir {
                        String::new()
                    } else {
                        MediaKind::attachment_mime(&entry.path.to_string_lossy()).to_string()
                    };
                    if !is_dir
                        && !mime_type.starts_with("image/")
                        && !mime_type.starts_with("audio/")
                        && !mime_type.starts_with("video/")
                        && mime_type != "application/pdf"
                    {
                        continue;
                    }
                    let parent = match entry
                        .path
                        .parent()
                        .and_then(|parent| parent.strip_prefix(&home.canonical).ok())
                    {
                        Some(parent) if !parent.as_os_str().is_empty() => {
                            format!("~/{}", parent.to_string_lossy())
                        }
                        _ => "~".to_string(),
                    };
                    media.entries.push(RemoteMediaEntry {
                        path: entry.path.to_string_lossy().into_owned(),
                        name: entry.name,
                        parent,
                        mime_type,
                        size: 0,
                        is_dir,
                        preview_data_url: String::new(),
                    });
                }
                media.entries.sort_by(|left, right| {
                    right.is_dir.cmp(&left.is_dir).then_with(|| {
                        left.name
                            .to_ascii_lowercase()
                            .cmp(&right.name.to_ascii_lowercase())
                    })
                });
                media.entries.truncate(100);
                if batch.ended {
                    media.phase = MediaPhase::Details;
                    live.commands.entity(target).remove::<DirectoryLease>();
                }
            } else {
                live.commands
                    .entity(target)
                    .insert(Response(SharedResponse::Media(Vec::new())));
            }
        } else {
            live.fail_stale(entity, accepted, target);
        }
        live.commands.entity(entity).despawn();
    }
}

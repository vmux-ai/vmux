use std::collections::HashSet;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{SharedFailure, SharedResponse};
use vmux_ecs::{EntityTarget, OperationTarget, Uuid};

use super::files::{FileFacts, Home};
use super::{CollectPhase, DetailsIo, Media, MediaPhase, PreviewIo, SubmitPhase};
use crate::remote::{Live, Response, Waiting};
use crate::service::runtime::AcpService;
use crate::service::task::{Accepted, Joined, JoinedResult, Loan, Output};

pub(super) struct PreviewPlugin;

impl Plugin for PreviewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (collect_details, collect_thumbnails)
                .chain()
                .in_set(CollectPhase::Preview),
        )
        .add_systems(
            Update,
            (submit_details, submit_thumbnails)
                .chain()
                .in_set(SubmitPhase::Preview),
        );
    }
}

fn submit_details(
    media: Query<
        (Entity, &Media, &EntityTarget<AcpService>, &Uuid, &Loan),
        (Without<Waiting>, Without<Response>),
    >,
    mut commands: Commands,
) {
    for (entity, media, owner, uuid, loan) in &media {
        if !matches!(media.phase, MediaPhase::Details) {
            continue;
        }
        let mut paths = Vec::new();
        for (index, entry) in media.entries.iter().enumerate() {
            if !entry.is_dir {
                paths.push((index, PathBuf::from(&entry.path)));
            }
        }
        let native = commands
            .spawn((
                Output::spawn_blocking(
                    loan,
                    Accepted {
                        owner: vmux_ecs::EntityTargetOps(*owner).entity(),
                        uuid: uuid.clone(),
                    },
                    move || FileFacts::batch(paths),
                ),
                OperationTarget::new(entity),
            ))
            .id();
        commands.entity(native).insert(DetailsIo);
        commands.entity(entity).insert(Waiting(native));
    }
}

fn collect_details(
    mut tasks: Query<
        (
            Entity,
            &mut Output<Vec<(usize, FileFacts)>>,
            &Joined,
            &Accepted,
            Option<&OperationTarget>,
        ),
        With<DetailsIo>,
    >,
    mut media: Query<(&mut Media, &Home)>,
    live: Live,
    mut commands: Commands,
) {
    for (entity, mut output, joined, accepted, target) in &mut tasks {
        if let Some(target) = live.accepts(entity, accepted, target) {
            commands.entity(target).remove::<Waiting>();
            if let Ok(facts) = JoinedResult::from((&mut *output, joined)).0
                && let Ok((mut media, home)) = media.get_mut(target)
            {
                let mut excluded = HashSet::new();
                for (index, facts) in facts {
                    let allowed = facts
                        .canonical
                        .as_ref()
                        .is_some_and(|canonical| canonical.starts_with(&home.canonical));
                    if !allowed {
                        excluded.insert(index);
                        continue;
                    }
                    if let Some(entry) = media.entries.get_mut(index) {
                        entry.size = facts
                            .metadata
                            .map(|metadata| metadata.len())
                            .unwrap_or_default();
                    }
                }
                if !excluded.is_empty() {
                    let mut position = 0usize;
                    media.entries.retain(|_| {
                        let keep = !excluded.contains(&position);
                        position += 1;
                        keep
                    });
                }
                media.phase = MediaPhase::Preview;
            } else {
                commands
                    .entity(target)
                    .insert(Response(SharedResponse::Failed(SharedFailure::Internal)));
            }
        } else if let Some(target) = live.matching(entity, accepted, target) {
            commands
                .entity(target)
                .remove::<Waiting>()
                .insert(Response(SharedResponse::Failed(SharedFailure::NoDesktop)));
        }
        commands.entity(entity).despawn();
    }
}

fn submit_thumbnails(
    mut media: Query<
        (Entity, &mut Media, &EntityTarget<AcpService>, &Uuid, &Loan),
        (Without<Waiting>, Without<Response>),
    >,
    mut commands: Commands,
) {
    for (entity, mut media, owner, uuid, loan) in &mut media {
        if !matches!(media.phase, MediaPhase::Preview) {
            continue;
        }
        let mut pending = false;
        while media.preview < media.entries.len() {
            let index = media.preview;
            media.preview += 1;
            let entry = &media.entries[index];
            if entry.is_dir
                || !entry.mime_type.starts_with("image/")
                || entry.size > media.remaining
                || entry.size > Media::MEDIA_THUMBNAIL_SOURCE_LIMIT
            {
                continue;
            }
            let Some(mime) = vmux_api::media::MediaKind::image_mime(&entry.path) else {
                continue;
            };
            if mime == "image/svg+xml" || mime == "image/avif" {
                continue;
            }
            let path = PathBuf::from(&entry.path);
            let native = commands
                .spawn((
                    Output::spawn_blocking(
                        loan,
                        Accepted {
                            owner: vmux_ecs::EntityTargetOps(*owner).entity(),
                            uuid: uuid.clone(),
                        },
                        move || {
                            MediaThumbnailReader(&path).read(
                                Media::MEDIA_THUMBNAIL_SOURCE_LIMIT,
                                Media::MEDIA_THUMBNAIL_MAX_EDGE,
                            )
                        },
                    ),
                    OperationTarget::new(entity),
                ))
                .id();
            commands.entity(native).insert(PreviewIo(index));
            commands.entity(entity).insert(Waiting(native));
            pending = true;
            break;
        }
        if !pending {
            commands
                .entity(entity)
                .insert(Response(SharedResponse::Media(std::mem::take(
                    &mut media.entries,
                ))));
        }
    }
}

fn collect_thumbnails(
    mut tasks: Query<(
        Entity,
        &mut Output<String>,
        &Joined,
        &Accepted,
        Option<&OperationTarget>,
        &PreviewIo,
    )>,
    mut media: Query<&mut Media>,
    live: Live,
    mut commands: Commands,
) {
    for (entity, mut output, joined, accepted, target, preview) in &mut tasks {
        if let Some(target) = live.accepts(entity, accepted, target) {
            commands.entity(target).remove::<Waiting>();
            if let Ok(data) = JoinedResult::from((&mut *output, joined)).0
                && !data.is_empty()
                && let Ok(mut media) = media.get_mut(target)
                && let Some(entry) = media.entries.get_mut(preview.0)
            {
                let size = entry.size;
                entry.preview_data_url = data;
                media.remaining = media.remaining.saturating_sub(size);
            }
        } else if let Some(target) = live.matching(entity, accepted, target) {
            commands
                .entity(target)
                .remove::<Waiting>()
                .insert(Response(SharedResponse::Failed(SharedFailure::NoDesktop)));
        }
        commands.entity(entity).despawn();
    }
}

struct MediaThumbnailReader<'a>(&'a std::path::Path);

impl MediaThumbnailReader<'_> {
    fn read(self, limit: u64, edge: u32) -> String {
        let Some(mime) = vmux_api::media::MediaKind::image_mime(&self.0.to_string_lossy()) else {
            return String::new();
        };
        if mime == "image/svg+xml" || mime == "image/avif" {
            return String::new();
        }
        let Ok(bytes) = vmux_path::BoundedFile::read_regular(self.0, limit) else {
            return String::new();
        };
        let Ok(image) = image::load_from_memory(&bytes) else {
            return String::new();
        };
        let thumbnail = image.thumbnail(edge, edge);
        let mut output = std::io::Cursor::new(Vec::new());
        if thumbnail
            .write_to(&mut output, image::ImageFormat::Png)
            .is_err()
        {
            return String::new();
        }
        format!(
            "data:image/png;base64,{}",
            base64::Engine::encode(
                &base64::engine::general_purpose::STANDARD,
                output.into_inner(),
            )
        )
    }
}

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, Order};

use crate::Settings;
use crate::debug::jobs::{
    CaptureOutput, CreateDirectory, HashFile, InspectPath, LinkPath, PathMetadata, RenamePath,
    WriteFile,
};
use crate::execution::Failure;
use crate::platform::Host;
use crate::product::ProductMetadata;
use crate::repository::Checkout;
use crate::steps::ProducedArtifacts;

use super::readiness::ReadinessTarget;
use super::state::{CommitSlot, File, ForInput, ForLibrary, PathSlot, StagingPath};
use super::{Captured, Complete, DecideStage, Facts, Failed, Io, IoRequest, Root, Sequence, Work};

pub(super) struct PublishPlugin;

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
enum PublishStep {
    Prepare,
    Commit,
}

impl bevy_app::Plugin for PublishPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (PublishStep::Prepare, PublishStep::Commit)
                .chain()
                .in_set(DecideStage::Start),
        )
        .add_systems(
            Update,
            (start, queue_inputs).chain().in_set(PublishStep::Prepare),
        )
        .add_systems(
            Update,
            (check, write, done).chain().in_set(PublishStep::Commit),
        );
    }
}

#[derive(Component, Clone)]
#[require(Work, PublishPhase)]
pub struct Publish;

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PublishPhase {
    #[default]
    Start,
    Queue,
    Check,
    Write,
    Done,
}

#[derive(Component)]
struct Stamp(Vec<u8>);

fn start(
    mut requests: Query<
        (
            Entity,
            &Publish,
            &Checkout,
            &Settings,
            &mut PublishPhase,
            &mut Sequence,
        ),
        (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
    >,
    facts: Facts,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, _, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, PublishPhase::Start) || facts.pending(entity) {
            continue;
        }
        let config = match crate::project_config::DxProjectConfig::try_from(&checkout.root) {
            Ok(config) => config,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from(error.to_string())));
                continue;
            }
        };
        let product = if bool::from(&config.targets) {
            match ProductMetadata::try_from((&settings.0, &checkout.root)) {
                Ok(product) => Some(product),
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(Failed(Failure::from(error.to_string())));
                    continue;
                }
            }
        } else {
            None
        };
        let target = match ReadinessTarget::try_from((checkout, &config, product.as_ref())) {
            Ok(target) => target,
            Err(error) => {
                commands.entity(entity).insert(Failed(error));
                continue;
            }
        };
        if Host::IS_MACOS
            && let Some(product) = &product
        {
            let name = format!("{} Dev.app", &product["VMUX_HOST_NAME"]);
            let path = crate::repository::CheckoutDirectory::from((checkout, "release"))
                .0
                .join(name);
            commands.spawn(IoRequest::from((
                &mut *sequence,
                entity,
                None,
                InspectPath(path),
                PathSlot,
            )));
        }
        commands.entity(entity).insert(target);
        *phase = PublishPhase::Queue;
        wake.0.wake_by_ref();
    }
}

fn queue_inputs(
    mut requests: Query<
        (
            Entity,
            &Publish,
            &Checkout,
            &Settings,
            &ReadinessTarget,
            &mut PublishPhase,
            &mut Sequence,
        ),
        (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
    >,
    facts: Facts,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, _, checkout, settings, target, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, PublishPhase::Queue) || facts.pending(entity) {
            continue;
        }
        let mut previous = None;
        for (order, path) in target.executables.iter().enumerate() {
            let source = commands
                .spawn((File(path.clone()), Order(order as u32), ChildOf(entity)))
                .id();
            previous = Some(
                commands
                    .spawn(IoRequest::from((
                        &mut *sequence,
                        entity,
                        previous,
                        InspectPath(path.clone()),
                        ForLibrary(source),
                    )))
                    .id(),
            );
            previous = Some(
                commands
                    .spawn(IoRequest::from((
                        &mut *sequence,
                        entity,
                        previous,
                        HashFile(path.clone()),
                        ForInput(source),
                    )))
                    .id(),
            );
        }
        commands.spawn(IoRequest::from((
            &mut *sequence,
            entity,
            previous,
            CaptureOutput::from((
                &settings.0,
                &checkout.root,
                "git".into(),
                ["rev-parse", "--short=7", "HEAD"]
                    .map(OsString::from)
                    .into(),
            )),
            CommitSlot,
            true,
        )));
        *phase = PublishPhase::Check;
        wake.0.wake_by_ref();
    }
}

fn check(
    mut requests: Query<
        (
            Entity,
            &Publish,
            &Checkout,
            &Settings,
            &mut PublishPhase,
            &mut Sequence,
        ),
        (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
    >,
    facts: Facts,
    targets: Query<&ReadinessTarget>,
    files: Query<(Entity, &File, &Order, &ChildOf)>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, _, checkout, _, mut phase, _) in &mut requests {
        if !matches!(*phase, PublishPhase::Check) || facts.pending(entity) {
            continue;
        }
        let Ok(target) = targets.get(entity) else {
            commands
                .entity(entity)
                .insert(Failed(Failure::from("Incomplete readiness stamp")));
            continue;
        };
        let mut sources: Vec<_> = files
            .iter()
            .filter(|(_, _, _, parent)| parent.parent() == entity)
            .collect();
        sources.sort_by_key(|(_, _, order, _)| order.0);
        let mut remaining: BTreeSet<&Path> =
            target.executables.iter().map(PathBuf::as_path).collect();
        let mut stamp = format!("{}\n", checkout.root.display());
        if let Some(commit) = facts.command_output::<CommitSlot>(entity) {
            stamp.push_str(&format!("head={commit}\n"));
        }
        let mut failed = false;
        for (source, file, _, _) in sources {
            if !remaining.remove(file.0.as_path()) {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from("Duplicate readiness stamp entry")));
                failed = true;
                break;
            }
            let valid = matches!(
                facts.related::<PathMetadata, ForLibrary>(entity, source),
                Some(PathMetadata(Some(metadata))) if metadata.is_file() && crate::platform::ExecutableFile::from(metadata).0
            );
            if !valid {
                commands.entity(entity).insert(Failed(Failure::from(format!(
                    "Missing executable: {}",
                    file.0.display()
                ))));
                failed = true;
                break;
            }
            let Some(checksum) = facts.digest(entity, source) else {
                failed = true;
                break;
            };
            stamp.push_str(&format!("{checksum}  {}\n", file.0.display()));
        }
        if failed {
            continue;
        }
        if !remaining.is_empty() {
            commands
                .entity(entity)
                .insert(Failed(Failure::from("Incomplete readiness stamp")));
            continue;
        }
        commands.entity(entity).insert(Stamp(stamp.into_bytes()));
        *phase = PublishPhase::Write;
        wake.0.wake_by_ref();
    }
}

fn write(
    mut requests: Query<
        (
            Entity,
            &Publish,
            &Checkout,
            &Settings,
            &mut PublishPhase,
            &mut Sequence,
        ),
        (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
    >,
    facts: Facts,
    stamps: Query<&Stamp>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, _, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, PublishPhase::Write) || facts.pending(entity) {
            continue;
        }
        let Ok(stamp) = stamps.get(entity) else {
            continue;
        };
        let debug = crate::repository::CheckoutDirectory::from((checkout, "debug")).0;
        let mut previous = None;
        let macos_bundle = crate::project_config::DxProjectConfig::try_from(&checkout.root)
            .is_ok_and(|config| bool::from(&config.targets));
        if Host::IS_MACOS && macos_bundle {
            if !matches!(facts.get::<_, PathSlot>(entity), Some(PathMetadata(None))) {
                commands.entity(entity).insert(Failed(Failure::from(
                    "Cannot publish debug app over existing artifact",
                )));
                continue;
            }
            let product = match ProductMetadata::try_from((&settings.0, &checkout.root)) {
                Ok(product) => product,
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(Failed(Failure::from(error.to_string())));
                    continue;
                }
            };
            let name = format!("{} Dev.app", &product["VMUX_HOST_NAME"]);
            previous = Some(
                commands
                    .spawn(IoRequest::from((
                        &mut *sequence,
                        entity,
                        previous,
                        CreateDirectory(
                            crate::repository::CheckoutDirectory::from((checkout, "release")).0,
                        ),
                        (),
                    )))
                    .id(),
            );
            previous = Some(
                commands
                    .spawn(IoRequest::from((
                        &mut *sequence,
                        entity,
                        previous,
                        LinkPath(
                            debug.join(&name),
                            crate::repository::CheckoutDirectory::from((checkout, "release"))
                                .0
                                .join(name),
                        ),
                        (),
                    )))
                    .id(),
            );
        }
        let ready = debug.join(".vmux-dev-ready");
        let temporary = PathBuf::from(StagingPath(&ready));
        previous = Some(
            commands
                .spawn(IoRequest::from((
                    &mut *sequence,
                    entity,
                    previous,
                    WriteFile(temporary.clone(), stamp.0.clone()),
                    (),
                )))
                .id(),
        );
        commands.spawn(IoRequest::from((
            &mut *sequence,
            entity,
            previous,
            RenamePath(temporary, ready),
            (),
        )));
        *phase = PublishPhase::Done;
        wake.0.wake_by_ref();
    }
}

fn done(
    mut requests: Query<
        (
            Entity,
            &Publish,
            &Checkout,
            &Settings,
            &mut PublishPhase,
            &mut Sequence,
        ),
        (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
    >,
    facts: Facts,
    targets: Query<&ReadinessTarget>,
    captured: Query<&Captured>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, _, checkout, _, phase, _) in &mut requests {
        if !matches!(*phase, PublishPhase::Done) || facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let debug = crate::repository::CheckoutDirectory::from((checkout, "debug")).0;
        let root = captured.get(entity).ok().map(|value| value.root);
        commands.write_message(crate::tui::Notice::from((
            root,
            format!("Debug build ready: {}", debug.display()),
        )));
        commands.write_message(crate::tui::Notice::from((root, "Run: vmux run")));
        let Ok(target) = targets.get(entity) else {
            commands
                .entity(entity)
                .insert(Failed(Failure::from("Incomplete readiness stamp")));
            continue;
        };
        let path = target.launch.clone();
        if let Some(root) = root {
            commands.write_message(crate::tui::ArtifactObserved {
                root,
                path: path.clone(),
                commit: None,
            });
        }
        commands
            .entity(entity)
            .insert((Complete, ProducedArtifacts(vec![path])));
        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::debug::Clear;
    use crate::debug::jobs::{Guard, Payload, Pending};
    use crate::debug::tests::Fixture;
    use std::fs;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use std::task::Waker;
    use vmux_job::CancelToken;

    #[test]
    fn unique_staging_paths_do_not_collide_with_stale_tmp_files() {
        let directory = tempfile::tempdir().unwrap();
        let ready = directory.path().join(".vmux-dev-ready");
        let legacy_tmp = directory.path().join(".vmux-dev-ready.tmp");
        fs::write(&legacy_tmp, b"leftover").unwrap();

        let first = PathBuf::from(StagingPath(&ready));
        let second = PathBuf::from(StagingPath(&ready));
        assert_ne!(first, second);
        assert_ne!(first, legacy_tmp);
        assert_eq!(first.parent(), ready.parent());

        let guard = Arc::new(Guard::from((
            None,
            Vec::new(),
            Arc::new(AtomicBool::new(false)),
            Waker::noop().clone(),
            None,
        )));
        let _first_lease = Payload::<Arc<Pending>>::try_from((
            WriteFile(first.clone(), b"ready-1".to_vec()),
            CancelToken::default(),
            guard.clone(),
        ))
        .unwrap();
        assert!(
            Payload::<()>::try_from((
                RenamePath(first, ready.clone()),
                CancelToken::default(),
                guard.clone()
            ))
            .is_ok()
        );
        let _second_lease = Payload::<Arc<Pending>>::try_from((
            WriteFile(second.clone(), b"ready-2".to_vec()),
            CancelToken::default(),
            guard.clone(),
        ))
        .unwrap();
        assert!(
            Payload::<()>::try_from((
                RenamePath(second, ready.clone()),
                CancelToken::default(),
                guard
            ))
            .is_ok()
        );
        assert_eq!(fs::read(&ready).unwrap(), b"ready-2");
    }

    #[test]
    fn clear_removes_stale_staging_tmp_files_without_touching_unrelated_files() {
        let mut fixture = Fixture::new();
        let debug = fixture.target.join("debug");
        let legacy_tmp = debug.join(".vmux-dev-ready.tmp");
        let pid_tmp = debug.join(".vmux-dev-ready.99999.0.tmp");
        let signed_tmp = debug.join("vmux.dev-signed.99999.1.tmp");
        let unrelated = debug.join("user-note.tmp");
        for path in [&legacy_tmp, &pid_tmp, &signed_tmp, &unrelated] {
            fs::write(path, b"fixture").unwrap();
        }

        assert_eq!(fixture.run(Clear), 0);
        assert!(!legacy_tmp.exists());
        assert!(!pid_tmp.exists());
        assert!(!signed_tmp.exists());
        assert!(unrelated.exists());
    }
}

use super::Complete;
use super::DecideStep;
use super::Failed;
use super::IoRequest;
use super::queries::Facts;
use super::requests::Signature;
use super::requests::SignaturePhase;
use super::state::BinarySlot;
use super::state::Consumed;
use super::state::EntitlementsSlot;
use super::state::Expected;
use super::state::ForInput;
use super::state::Input;
use super::state::SignatureSlot;
use super::state::StagingPath;
use super::state::StampSlot;
use crate::debug::jobs::CaptureOutput;
use crate::debug::jobs::HashFile;
use crate::debug::jobs::InspectPath;
use crate::debug::jobs::PathMetadata;
use crate::debug::jobs::ReadFile;
use crate::debug::jobs::RenamePath;
use crate::debug::jobs::ToolOutput;
use crate::debug::jobs::WriteFile;
use crate::environment::RequiredEnvVar;
use crate::execution::Failure;
use crate::product::ProductMetadata;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use sha2::Digest;
use sha2::Sha256;
use std::path::PathBuf;
use vmux_ecs::JobWake;
use vmux_ecs::Order;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum FingerprintPhase {
    Hash,
    Cache,
}

pub(super) struct FingerprintPlugin;

impl bevy_app::Plugin for FingerprintPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (FingerprintPhase::Hash, FingerprintPhase::Cache)
                .chain()
                .in_set(DecideStep::Fingerprint),
        )
        .add_systems(
            Update,
            (read_signature_inputs, hash_inputs)
                .chain()
                .in_set(FingerprintPhase::Hash),
        )
        .add_systems(
            Update,
            (inspect_cache, write_stamp, signature_cache)
                .chain()
                .in_set(FingerprintPhase::Cache),
        );
    }
}

fn read_signature_inputs(
    mut requests: Query<
        super::queries::RequestRow<Signature, SignaturePhase>,
        super::queries::ActiveRequest,
    >,
    facts: Facts,
    inputs: Query<(Entity, &Input, &Order, &ChildOf)>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for row in &mut requests {
        let (entity, request, checkout, settings, mut phase, mut sequence) = (
            row.entity,
            row.request,
            row.checkout,
            row.settings,
            row.phase,
            row.sequence,
        );
        if !matches!(*phase, SignaturePhase::Start | SignaturePhase::Refresh) {
            continue;
        }

        let Signature { binary, stamp, .. } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let product = match ProductMetadata::try_from((&settings.0, &checkout.root)) {
            Ok(product) => product,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from(error.to_string())));
                continue;
            }
        };
        let mut previous = Some(
            commands
                .spawn(IoRequest::from((
                    &mut *sequence,
                    entity,
                    None,
                    HashFile((&product["VMUX_HOST_DEV_ENTITLEMENTS"]).into()),
                    EntitlementsSlot,
                )))
                .id(),
        );
        let mut sources = inputs
            .iter()
            .filter(|(_, _, _, parent)| parent.parent() == entity)
            .collect::<Vec<_>>();
        sources.sort_by_key(|(_, _, order, _)| order.0);
        for (source, input, _, _) in sources {
            previous = Some(
                commands
                    .spawn(IoRequest::from((
                        &mut *sequence,
                        entity,
                        previous,
                        HashFile(input.0.clone()),
                        ForInput(source),
                    )))
                    .id(),
            );
        }
        if *phase == SignaturePhase::Start {
            previous = Some(
                commands
                    .spawn(IoRequest::from((
                        &mut *sequence,
                        entity,
                        previous,
                        InspectPath(stamp.clone()),
                        StampSlot,
                    )))
                    .id(),
            );
            commands.spawn(IoRequest::from((
                &mut *sequence,
                entity,
                previous,
                InspectPath(binary.clone()),
                BinarySlot,
            )));
            *phase = SignaturePhase::Inputs;
        } else {
            commands.spawn(IoRequest::from((
                &mut *sequence,
                entity,
                previous,
                HashFile(binary.clone()),
                BinarySlot,
            )));
            *phase = SignaturePhase::Record;
        }

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn hash_inputs(
    mut requests: Query<
        super::queries::RequestRow<Signature, SignaturePhase>,
        super::queries::ActiveRequest,
    >,
    facts: Facts,
    inputs: Query<(Entity, &Input, &Order, &ChildOf)>,
    consumed_query: Query<&Consumed>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for row in &mut requests {
        let (entity, request, checkout, settings, mut phase) = (
            row.entity,
            row.request,
            row.checkout,
            row.settings,
            row.phase,
        );
        if !matches!(*phase, SignaturePhase::Inputs | SignaturePhase::Record) {
            continue;
        }

        let Signature { suffix, binary, .. } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match ProductMetadata::try_from((&settings.0, &checkout.root)) {
            Ok(product) => product,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from(error.to_string())));
                continue;
            }
        };

        let identity =
            match RequiredEnvVar::try_from((&settings.0, "APPLE_SIGNING_IDENTITY")).map(|v| v.0) {
                Ok(identity) => identity,
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(Failed(Failure::from(error.to_string())));
                    continue;
                }
            };
        let mut hash = Sha256::new();
        hash.update(identity.as_encoded_bytes());
        let Some(entitlements) = facts.text::<EntitlementsSlot>(entity) else {
            continue;
        };
        hash.update(entitlements.as_bytes());
        let mut external = hash.clone();
        let mut sources = inputs
            .iter()
            .filter(|(_, _, _, parent)| parent.parent() == entity)
            .collect::<Vec<_>>();
        sources.sort_by_key(|(_, _, order, _)| order.0);
        let mut pending = false;
        for (source, input_path, _, _) in sources {
            let Some(input) = facts.digest(entity, source) else {
                pending = true;
                break;
            };
            hash.update(input.as_bytes());
            if input_path.0 != *binary {
                external.update(input.as_bytes());
            }
        }
        if pending {
            continue;
        }
        let value = format!("{:x}{suffix}", hash.finalize());
        let consumed = format!("{:x}{suffix}", external.finalize());
        if *phase == SignaturePhase::Record {
            if !consumed_query
                .get(entity)
                .is_ok_and(|initial| initial.0 == consumed)
            {
                commands.entity(entity).insert(Failed(Failure::from(
                    "Signing inputs changed while the signature was prepared",
                )));
                continue;
            }
        } else {
            commands.entity(entity).insert(Consumed(consumed));
        }
        commands.entity(entity).insert(Expected(value.clone()));

        *phase = if *phase == SignaturePhase::Record {
            SignaturePhase::Save
        } else {
            SignaturePhase::InspectCache
        };

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn inspect_cache(
    mut requests: Query<
        super::queries::RequestRow<Signature, SignaturePhase>,
        super::queries::ActiveRequest,
    >,
    facts: Facts,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for row in &mut requests {
        let (entity, request, checkout, settings, mut phase, mut sequence) = (
            row.entity,
            row.request,
            row.checkout,
            row.settings,
            row.phase,
            row.sequence,
        );
        if !matches!(*phase, SignaturePhase::InspectCache) {
            continue;
        }

        let Signature {
            path,
            binary,
            stamp,
            ..
        } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match ProductMetadata::try_from((&settings.0, &checkout.root)) {
            Ok(product) => product,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from(error.to_string())));
                continue;
            }
        };
        let exists = matches!(facts.get::<_, StampSlot>(entity), Some(PathMetadata(Some(metadata))) if metadata.is_file())
            && matches!(facts.get::<_, BinarySlot>(entity), Some(PathMetadata(Some(metadata))) if metadata.is_file());
        if exists {
            let previous = Some(
                commands
                    .spawn(IoRequest::from((
                        &mut *sequence,
                        entity,
                        None,
                        ReadFile(stamp.clone()),
                        StampSlot,
                    )))
                    .id(),
            );
            let previous = Some(
                commands
                    .spawn(IoRequest::from((
                        &mut *sequence,
                        entity,
                        previous,
                        HashFile(binary.clone()),
                        BinarySlot,
                    )))
                    .id(),
            );
            commands.spawn(IoRequest::from((
                &mut *sequence,
                entity,
                previous,
                CaptureOutput::from((
                    &settings.0,
                    &checkout.root,
                    "codesign".into(),
                    vec![
                        "--verify".into(),
                        "--strict".into(),
                        path.as_os_str().into(),
                    ],
                )),
                SignatureSlot,
                true,
            )));
            *phase = SignaturePhase::Cache;
        } else {
            *phase = SignaturePhase::Prepare;
        }

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn write_stamp(
    mut requests: Query<
        super::queries::RequestRow<Signature, SignaturePhase>,
        super::queries::ActiveRequest,
    >,
    facts: Facts,
    expected_query: Query<&Expected>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for row in &mut requests {
        let (entity, request, checkout, settings, mut phase, mut sequence) = (
            row.entity,
            row.request,
            row.checkout,
            row.settings,
            row.phase,
            row.sequence,
        );
        if !matches!(*phase, SignaturePhase::Save) {
            continue;
        }

        let Signature { stamp, .. } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match ProductMetadata::try_from((&settings.0, &checkout.root)) {
            Ok(product) => product,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from(error.to_string())));
                continue;
            }
        };

        let Ok(expected) = expected_query.get(entity) else {
            continue;
        };
        let value = &expected.0;
        let Some(checksum) = facts.text::<BinarySlot>(entity) else {
            continue;
        };
        let temporary = PathBuf::from(StagingPath(stamp));
        let previous = Some(
            commands
                .spawn(IoRequest::from((
                    &mut *sequence,
                    entity,
                    None,
                    WriteFile(
                        temporary.clone(),
                        format!("{value}\n{checksum}\n").into_bytes(),
                    ),
                    (),
                )))
                .id(),
        );
        commands.spawn(IoRequest::from((
            &mut *sequence,
            entity,
            previous,
            RenamePath(temporary, stamp.clone()),
            (),
        )));
        *phase = SignaturePhase::Done;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn signature_cache(
    mut requests: Query<
        super::queries::RequestRow<Signature, SignaturePhase>,
        super::queries::ActiveRequest,
    >,
    facts: Facts,
    expected_query: Query<&Expected>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for row in &mut requests {
        let (entity, checkout, settings, mut phase) =
            (row.entity, row.checkout, row.settings, row.phase);
        if !matches!(*phase, SignaturePhase::Cache) {
            continue;
        }

        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match ProductMetadata::try_from((&settings.0, &checkout.root)) {
            Ok(product) => product,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from(error.to_string())));
                continue;
            }
        };

        let Some(actual) = facts.text::<StampSlot>(entity) else {
            continue;
        };
        let Some(checksum) = facts.text::<BinarySlot>(entity) else {
            continue;
        };
        let Some(ToolOutput(output)) = facts.get::<_, SignatureSlot>(entity) else {
            continue;
        };
        let Ok(expected) = expected_query.get(entity) else {
            continue;
        };
        if actual == format!("{}\n{checksum}\n", expected.0) && output.status.success() {
            commands.entity(entity).insert(Complete);
            continue;
        }
        *phase = SignaturePhase::Prepare;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

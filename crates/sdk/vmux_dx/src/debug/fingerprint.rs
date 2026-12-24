use super::Complete;
use super::DecideStep;
use super::Failed;
use super::IoWriter;
use super::queries::Facts;
use super::requests::Signature;
use super::requests::SignaturePhase;
use super::state::BinarySlot;
use super::state::Binding;
use super::state::Consumed;
use super::state::Copied;
use super::state::CopyFrom;
use super::state::EntitlementsSlot;
use super::state::Expected;
use super::state::ForInput;
use super::state::Input;
use super::state::Linking;
use super::state::Rpath;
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
use crate::execution::Failure;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use sha2::Digest;
use sha2::Sha256;
use vmux_ecs::JobWake;
use vmux_ecs::Order;

pub(super) struct FingerprintPlugin;

impl bevy_app::Plugin for FingerprintPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                read_signature_inputs,
                hash_inputs,
                inspect_cache,
                write_stamp,
                signature_cache,
            )
                .chain()
                .in_set(DecideStep::Fingerprint),
        );
    }
}

#[derive(SystemParam)]
pub(super) struct SignatureData<'w, 's> {
    pub(super) inputs: Query<'w, 's, (Entity, &'static Input, &'static Order, &'static ChildOf)>,
    pub(super) expected: Query<'w, 's, &'static Expected>,
    pub(super) consumed: Query<'w, 's, &'static Consumed>,
    pub(super) preparation: Query<
        'w,
        's,
        (
            Option<&'static CopyFrom>,
            Option<&'static Copied>,
            Option<&'static Linking>,
        ),
    >,
    pub(super) links: Query<
        'w,
        's,
        (
            Entity,
            Option<&'static Rpath>,
            Option<&'static Binding>,
            &'static Order,
            &'static ChildOf,
        ),
    >,
}

fn read_signature_inputs(
    mut requests: Query<
        super::queries::RequestRow<Signature, SignaturePhase>,
        super::queries::ActiveRequest,
    >,
    facts: Facts,
    spec: SignatureData,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, SignaturePhase::Start | SignaturePhase::Refresh) {
            continue;
        }

        let Signature { binary, stamp, .. } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let mut previous = None;

        io.request(
            &mut sequence,
            entity,
            &mut previous,
            HashFile(product.value("VMUX_HOST_DEV_ENTITLEMENTS").into()),
            EntitlementsSlot,
            false,
        );
        let mut sources = spec
            .inputs
            .iter()
            .filter(|(_, _, _, parent)| parent.parent() == entity)
            .collect::<Vec<_>>();
        sources.sort_by_key(|(_, _, order, _)| order.0);
        for (source, input, _, _) in sources {
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                HashFile(input.0.clone()),
                ForInput(source),
                false,
            );
        }
        if *phase == SignaturePhase::Start {
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                InspectPath(stamp.clone()),
                StampSlot,
                false,
            );
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                InspectPath(binary.clone()),
                BinarySlot,
                false,
            );
            *phase = SignaturePhase::Inputs;
        } else {
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                HashFile(binary.clone()),
                BinarySlot,
                false,
            );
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
    spec: SignatureData,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, _sequence) in &mut requests {
        if !matches!(*phase, SignaturePhase::Inputs | SignaturePhase::Record) {
            continue;
        }

        let Signature { suffix, binary, .. } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };

        let identity = match settings.0.required("APPLE_SIGNING_IDENTITY") {
            Ok(identity) => identity,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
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
        let mut sources = spec
            .inputs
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
            if !spec
                .consumed
                .get(entity)
                .is_ok_and(|initial| initial.0 == consumed)
            {
                io.commands.entity(entity).insert(Failed(Failure::message(
                    "Signing inputs changed while the signature was prepared",
                )));
                continue;
            }
        } else {
            io.commands.entity(entity).insert(Consumed(consumed));
        }
        io.commands.entity(entity).insert(Expected(value.clone()));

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
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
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
        let _product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let mut previous = None;
        let exists = matches!(facts.get::<_, StampSlot>(entity), Some(PathMetadata(Some(metadata))) if metadata.is_file())
            && matches!(facts.get::<_, BinarySlot>(entity), Some(PathMetadata(Some(metadata))) if metadata.is_file());
        if exists {
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                ReadFile(stamp.clone()),
                StampSlot,
                false,
            );
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                HashFile(binary.clone()),
                BinarySlot,
                false,
            );
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                CaptureOutput::new(
                    &settings.0,
                    &checkout.root,
                    "codesign".into(),
                    vec![
                        "--verify".into(),
                        "--strict".into(),
                        path.as_os_str().into(),
                    ],
                ),
                SignatureSlot,
                true,
            );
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
    spec: SignatureData,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, SignaturePhase::Save) {
            continue;
        }

        let Signature { stamp, .. } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let mut previous = None;

        let Ok(expected) = spec.expected.get(entity) else {
            continue;
        };
        let value = &expected.0;
        let Some(checksum) = facts.text::<BinarySlot>(entity) else {
            continue;
        };
        let temporary = StagingPath(stamp).unique();
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            WriteFile(
                temporary.clone(),
                format!("{value}\n{checksum}\n").into_bytes(),
            ),
            (),
            false,
        );
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            RenamePath(temporary, stamp.clone()),
            (),
            false,
        );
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
    spec: SignatureData,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, _request, checkout, settings, mut phase, _sequence) in &mut requests {
        if !matches!(*phase, SignaturePhase::Cache) {
            continue;
        }

        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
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
        let Ok(expected) = spec.expected.get(entity) else {
            continue;
        };
        if actual == format!("{}\n{checksum}\n", expected.0) && output.status.success() {
            io.commands.entity(entity).insert(Complete);
            continue;
        }
        *phase = SignaturePhase::Prepare;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

use super::DecideStep;
use super::Failed;
use super::IoRequest;
use super::queries::Facts;
use super::requests::Signature;
use super::requests::SignaturePhase;
use super::state::Copied;
use super::state::CopyFrom;
use super::state::FormatSlot;
use super::state::LibrariesSlot;
use super::state::Linking;
use super::state::RpathsSlot;
use crate::debug::jobs::CaptureOutput;
use crate::debug::jobs::CopyFile;
use crate::debug::jobs::CreateDirectory;
use crate::execution::Failure;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;

pub(super) struct SigningPlugin;

impl bevy_app::Plugin for SigningPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                prepare_signature,
                copy_binary,
                inspect_format,
                sign_bundle,
                signature_format,
            )
                .chain()
                .in_set(DecideStep::Signing),
        );
    }
}

fn prepare_signature(
    mut requests: Query<
        super::queries::RequestRow<Signature, SignaturePhase>,
        super::queries::ActiveRequest,
    >,
    facts: Facts,
    preparation: Query<(Option<&CopyFrom>, Option<&Copied>)>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, request, checkout, settings, mut phase, _sequence) in &mut requests {
        if !matches!(*phase, SignaturePhase::Prepare) {
            continue;
        }

        let Signature { identifier, .. } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };

        let Ok((copy, copied)) = preparation.get(entity) else {
            continue;
        };
        *phase = if copy.is_some() && copied.is_none() {
            SignaturePhase::Copy
        } else if identifier.is_some() {
            SignaturePhase::InspectFormat
        } else {
            SignaturePhase::Sign
        };

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn copy_binary(
    mut requests: Query<
        super::queries::RequestRow<Signature, SignaturePhase>,
        super::queries::ActiveRequest,
    >,
    facts: Facts,
    preparation: Query<(Option<&CopyFrom>, Option<&Linking>)>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, SignaturePhase::Copy) {
            continue;
        }

        let Signature { binary, .. } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let mut previous = None;

        let Ok((copy, linking)) = preparation.get(entity) else {
            continue;
        };
        let Some(copy) = copy else {
            *phase = SignaturePhase::Prepare;
            continue;
        };
        if let Some(parent) = binary.parent() {
            previous = Some(
                commands
                    .spawn(IoRequest::from((
                        &mut *sequence,
                        entity,
                        previous,
                        CreateDirectory(parent.to_owned()),
                        (),
                    )))
                    .id(),
            );
        }
        previous = Some(
            commands
                .spawn(IoRequest::from((
                    &mut *sequence,
                    entity,
                    previous,
                    CopyFile(copy.0.clone(), binary.clone()),
                    (),
                )))
                .id(),
        );
        commands.entity(entity).insert(Copied);
        if linking.is_some() {
            previous = Some(
                commands
                    .spawn(IoRequest::from((
                        &mut *sequence,
                        entity,
                        previous,
                        CaptureOutput::new(
                            &settings.0,
                            &checkout.root,
                            "otool".into(),
                            vec!["-l".into(), binary.as_os_str().into()],
                        ),
                        RpathsSlot,
                    )))
                    .id(),
            );
            commands.spawn(IoRequest::from((
                &mut *sequence,
                entity,
                previous,
                CaptureOutput::new(
                    &settings.0,
                    &checkout.root,
                    "otool".into(),
                    vec!["-L".into(), binary.as_os_str().into()],
                ),
                LibrariesSlot,
            )));
            *phase = SignaturePhase::Rpaths;
        } else {
            *phase = SignaturePhase::Prepare;
        }

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn inspect_format(
    mut requests: Query<
        super::queries::RequestRow<Signature, SignaturePhase>,
        super::queries::ActiveRequest,
    >,
    facts: Facts,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, SignaturePhase::InspectFormat) {
            continue;
        }

        let Signature { binary, .. } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };

        commands.spawn(IoRequest::from((
            &mut *sequence,
            entity,
            None,
            CaptureOutput::new(
                &settings.0,
                &checkout.root,
                "file".into(),
                vec![binary.as_os_str().into()],
            ),
            FormatSlot,
        )));
        *phase = SignaturePhase::Format;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn sign_bundle(
    mut requests: Query<
        super::queries::RequestRow<Signature, SignaturePhase>,
        super::queries::ActiveRequest,
    >,
    facts: Facts,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, SignaturePhase::Sign) {
            continue;
        }

        let Signature { path, .. } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let identity = match settings.0.required("APPLE_SIGNING_IDENTITY") {
            Ok(identity) => identity,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let mut arguments = vec![
            "--force".into(),
            "--sign".into(),
            identity.to_owned(),
            "--options".into(),
            "runtime".into(),
            "--entitlements".into(),
            super::requests::SignatureEntitlements::from((request, checkout, &product))
                .0
                .into_os_string(),
        ];
        if let Some(keychain) = settings.0.get("CODESIGN_KEYCHAIN") {
            arguments.extend(["--keychain".into(), keychain.to_owned()]);
        }
        arguments.push(path.as_os_str().into());
        let previous = Some(
            commands
                .spawn(IoRequest::from((
                    &mut *sequence,
                    entity,
                    None,
                    CaptureOutput::new(&settings.0, &checkout.root, "codesign".into(), arguments),
                    (),
                )))
                .id(),
        );
        commands.spawn(IoRequest::from((
            &mut *sequence,
            entity,
            previous,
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
            (),
        )));
        *phase = SignaturePhase::Refresh;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn signature_format(
    mut requests: Query<
        super::queries::RequestRow<Signature, SignaturePhase>,
        super::queries::ActiveRequest,
    >,
    facts: Facts,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, SignaturePhase::Format) {
            continue;
        }

        let Signature {
            path, identifier, ..
        } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };

        let Some(format) = facts.text::<FormatSlot>(entity) else {
            continue;
        };
        if !format.contains("Mach-O") {
            commands.entity(entity).insert(Failed(Failure::message(
                "Cannot sign a non-Mach-O development binary",
            )));
            continue;
        }
        let identity = match settings.0.required("APPLE_SIGNING_IDENTITY") {
            Ok(identity) => identity,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let mut arguments = vec![
            "--force".into(),
            "--sign".into(),
            identity.to_owned(),
            "--options".into(),
            "runtime".into(),
            "--entitlements".into(),
            super::requests::SignatureEntitlements::from((request, checkout, &product))
                .0
                .into_os_string(),
        ];
        if let Some(keychain) = settings.0.get("CODESIGN_KEYCHAIN") {
            arguments.extend(["--keychain".into(), keychain.to_owned()]);
        }
        let Some(identifier) = identifier.as_ref() else {
            commands.entity(entity).insert(Failed(Failure::message(
                "Missing signing identifier for development binary",
            )));
            continue;
        };
        arguments.extend([
            "--identifier".into(),
            identifier.as_str().into(),
            path.as_os_str().into(),
        ]);
        let previous = Some(
            commands
                .spawn(IoRequest::from((
                    &mut *sequence,
                    entity,
                    None,
                    CaptureOutput::new(&settings.0, &checkout.root, "codesign".into(), arguments),
                    (),
                )))
                .id(),
        );
        commands.spawn(IoRequest::from((
            &mut *sequence,
            entity,
            previous,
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
            (),
        )));
        *phase = SignaturePhase::Refresh;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

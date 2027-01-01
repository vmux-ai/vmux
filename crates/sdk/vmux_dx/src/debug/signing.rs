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
use crate::environment::{EnvVar, RequiredEnvVar};
use crate::execution::Failure;
use crate::product::ProductMetadata;
use crate::project_config::DxProjectConfig;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::ffi::OsString;
use std::path::PathBuf;
use vmux_ecs::JobWake;

pub(super) struct SigningPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum SigningPhase {
    Prepare,
    Sign,
}

impl bevy_app::Plugin for SigningPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (SigningPhase::Prepare, SigningPhase::Sign)
                .chain()
                .in_set(DecideStep::Signing),
        )
        .add_systems(
            Update,
            (prepare_signature, copy_binary, inspect_format)
                .chain()
                .in_set(SigningPhase::Prepare),
        )
        .add_systems(
            Update,
            (sign_bundle, signature_format)
                .chain()
                .in_set(SigningPhase::Sign),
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
    for row in &mut requests {
        let (entity, request, checkout, settings, mut phase) = (
            row.entity,
            row.request,
            row.checkout,
            row.settings,
            row.phase,
        );
        if !matches!(*phase, SignaturePhase::Prepare) {
            continue;
        }

        let Signature { identifier, .. } = request;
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
    for row in &mut requests {
        let (entity, request, checkout, settings, mut phase, mut sequence) = (
            row.entity,
            row.request,
            row.checkout,
            row.settings,
            row.phase,
            row.sequence,
        );
        if !matches!(*phase, SignaturePhase::Copy) {
            continue;
        }

        let Signature { binary, .. } = request;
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
                        CaptureOutput::from((
                            &settings.0,
                            &checkout.root,
                            "otool".into(),
                            vec!["-l".into(), binary.as_os_str().into()],
                        )),
                        RpathsSlot,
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
                    "otool".into(),
                    vec!["-L".into(), binary.as_os_str().into()],
                )),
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
    for row in &mut requests {
        let (entity, request, checkout, settings, mut phase, mut sequence) = (
            row.entity,
            row.request,
            row.checkout,
            row.settings,
            row.phase,
            row.sequence,
        );
        if !matches!(*phase, SignaturePhase::InspectFormat) {
            continue;
        }

        let Signature { binary, .. } = request;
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

        commands.spawn(IoRequest::from((
            &mut *sequence,
            entity,
            None,
            CaptureOutput::from((
                &settings.0,
                &checkout.root,
                "file".into(),
                vec![binary.as_os_str().into()],
            )),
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
    for row in &mut requests {
        let (entity, request, checkout, settings, mut phase, mut sequence) = (
            row.entity,
            row.request,
            row.checkout,
            row.settings,
            row.phase,
            row.sequence,
        );
        if !matches!(*phase, SignaturePhase::Sign) {
            continue;
        }

        let Signature { path, .. } = request;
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
        let entitlements: PathBuf = DxProjectConfig::try_from(&checkout.root)
            .ok()
            .and_then(|c| c.targets.desktop)
            .and_then(|d| {
                let name = request.path.file_name()?.to_str()?;
                d.helpers
                    .into_iter()
                    .find(|h| h.bin == name)
                    .and_then(|h| h.entitlements)
                    .map(|p| checkout.root.join(p))
            })
            .unwrap_or_else(|| (&product["VMUX_HOST_DEV_ENTITLEMENTS"]).into());
        let mut arguments = vec![
            "--force".into(),
            "--sign".into(),
            identity.to_owned(),
            "--options".into(),
            "runtime".into(),
            "--entitlements".into(),
            entitlements.into_os_string(),
        ];
        if let Some(keychain) = EnvVar::from((&settings.0, "CODESIGN_KEYCHAIN")).0 {
            arguments.extend(["--keychain".into(), keychain.to_owned()]);
        }
        arguments.push(path.as_os_str().into());
        let previous = Some(
            commands
                .spawn(IoRequest::from((
                    &mut *sequence,
                    entity,
                    None,
                    CaptureOutput::from((
                        &settings.0,
                        &checkout.root,
                        "codesign".into(),
                        arguments,
                    )),
                    (),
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
    for row in &mut requests {
        let (entity, request, checkout, settings, mut phase, mut sequence) = (
            row.entity,
            row.request,
            row.checkout,
            row.settings,
            row.phase,
            row.sequence,
        );
        if !matches!(*phase, SignaturePhase::Format) || facts.pending(entity) {
            continue;
        }
        let Signature {
            path, identifier, ..
        } = request;
        let Some(format) = facts.text::<FormatSlot>(entity) else {
            continue;
        };
        let args = (|| -> Result<Vec<OsString>, String> {
            let product = ProductMetadata::try_from((&settings.0, &checkout.root))
                .map_err(|e| e.to_string())?;
            if !format.contains("Mach-O") {
                return Err("Cannot sign a non-Mach-O development binary".into());
            }
            let identity = RequiredEnvVar::try_from((&settings.0, "APPLE_SIGNING_IDENTITY"))
                .map(|v| v.0)
                .map_err(|e| e.to_string())?;
            let id = identifier
                .as_deref()
                .ok_or_else(|| "Missing signing identifier for development binary".to_string())?;
            let ent: PathBuf = DxProjectConfig::try_from(&checkout.root)
                .ok()
                .and_then(|c| c.targets.desktop)
                .and_then(|d| {
                    let name = request.path.file_name()?.to_str()?;
                    let h = d.helpers.into_iter().find(|h| h.bin == name)?;
                    h.entitlements.map(|p| checkout.root.join(p))
                })
                .unwrap_or_else(|| (&product["VMUX_HOST_DEV_ENTITLEMENTS"]).into());
            let mut args = vec![
                "--force".into(),
                "--sign".into(),
                identity.to_owned(),
                "--options".into(),
                "runtime".into(),
                "--entitlements".into(),
                ent.into_os_string(),
            ];
            if let Some(keychain) = EnvVar::from((&settings.0, "CODESIGN_KEYCHAIN")).0 {
                args.extend(["--keychain".into(), keychain.to_owned()]);
            }
            args.extend(["--identifier".into(), id.into(), path.as_os_str().into()]);
            Ok(args)
        })();
        let arguments = match args {
            Ok(arguments) => arguments,
            Err(message) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from(message)));
                continue;
            }
        };
        let sign_job =
            CaptureOutput::from((&settings.0, &checkout.root, "codesign".into(), arguments));
        let verify_args = vec![
            "--verify".into(),
            "--strict".into(),
            path.as_os_str().into(),
        ];
        let verify_job =
            CaptureOutput::from((&settings.0, &checkout.root, "codesign".into(), verify_args));
        let previous = Some(
            commands
                .spawn(IoRequest::from((
                    &mut *sequence,
                    entity,
                    None,
                    sign_job,
                    (),
                )))
                .id(),
        );
        commands.spawn(IoRequest::from((
            &mut *sequence,
            entity,
            previous,
            verify_job,
            (),
        )));
        *phase = SignaturePhase::Refresh;
        wake.0.wake_by_ref();
    }
}

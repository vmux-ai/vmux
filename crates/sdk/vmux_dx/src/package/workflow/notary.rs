use super::Before;
use super::Bundle;
use super::DecideStep;
use super::Scope;
use super::queries::CaptureRequest;
use super::state::Complete;
use super::state::Owner;
use super::state::Phase;
use super::state::Purpose;
use super::state::PurposeKind;
use crate::environment::{EnvVar, RequiredEnvVar};
use crate::execution::Failure;
use crate::storage_runtime::jobs::ToolOutput;
use crate::{CheckoutSettings, CheckoutSettingsItem};
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::ffi::OsStr;
use std::ffi::OsString;

pub(super) struct NotaryPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Step {
    Notarize,
    Finalize,
}

impl bevy_app::Plugin for NotaryPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Step::Notarize, Step::Finalize)
                .chain()
                .in_set(DecideStep::Notary),
        )
        .add_systems(
            Update,
            (verify_signature, notarize).chain().in_set(Step::Notarize),
        )
        .add_systems(
            Update,
            (staple, assess, complete_callbacks)
                .chain()
                .in_set(Step::Finalize),
        );
    }
}

fn verify_signature(
    mut requests: Query<(Entity, &Scope, &mut Phase), super::queries::ActiveRequest>,
    contexts: Query<CheckoutSettings>,
    bundles: Query<&Bundle>,
    pending: Query<&Owner, super::queries::PendingFilter>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase) in &mut requests {
        if *phase != Phase::Signature || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let (Ok(CheckoutSettingsItem { checkout, settings }), Ok(bundle)) =
            (contexts.get(scope.context), bundles.get(entity))
        else {
            continue;
        };
        commands.spawn(CaptureRequest::from((
            entity,
            Purpose::from(PurposeKind::Copy),
            checkout,
            settings,
            "codesign",
            vec![
                "--verify".into(),
                "--deep".into(),
                "--strict".into(),
                bundle.0.clone().into_os_string(),
            ],
        )));
        *phase = Phase::NotaryArchive;
    }
}

fn notarize(
    mut requests: Query<(Entity, &Scope, &mut Phase), super::queries::ActiveRequest>,
    contexts: Query<CheckoutSettings>,
    bundles: Query<&Bundle>,
    outputs: Query<(Entity, &Owner, &Purpose, &ToolOutput), With<super::state::Received>>,
    pending: Query<&Owner, super::queries::PendingFilter>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase) in &mut requests {
        if !matches!(
            *phase,
            Phase::NotaryArchive | Phase::NotarySubmit | Phase::NotaryReceipt
        ) || pending.iter().any(|owner| owner.0 == entity)
        {
            continue;
        };
        let (Ok(CheckoutSettingsItem { checkout, settings }), Ok(bundle)) =
            (contexts.get(scope.context), bundles.get(entity))
        else {
            continue;
        };
        if *phase == Phase::NotaryArchive {
            if EnvVar::from((&settings.0, "SKIP_NOTARIZE")).0 == Some(OsStr::new("1")) {
                commands.entity(entity).insert(Complete);
                *phase = Phase::Done;
            } else {
                commands.spawn(CaptureRequest::from((
                    entity,
                    Purpose::from(PurposeKind::Copy),
                    checkout,
                    settings,
                    "ditto",
                    vec![
                        "-c".into(),
                        "-k".into(),
                        "--keepParent".into(),
                        bundle.0.clone().into_os_string(),
                        bundle.0.with_extension("notarize.zip").into_os_string(),
                    ],
                )));
                *phase = Phase::NotarySubmit;
            }
        } else if *phase == Phase::NotarySubmit {
            let result = (|| -> crate::Result<Vec<OsString>> {
                let mut args = vec![
                    "notarytool".into(),
                    "submit".into(),
                    bundle.0.with_extension("notarize.zip").into_os_string(),
                ];
                for (flag, key) in [
                    ("--apple-id", "APPLE_ID"),
                    ("--password", "APPLE_APP_PASSWORD"),
                    ("--team-id", "APPLE_TEAM_ID"),
                ] {
                    args.push(flag.into());
                    args.push(RequiredEnvVar::try_from((&settings.0, key))?.0.to_owned());
                }
                args.extend(["--wait".into(), "--output-format".into(), "json".into()]);
                Ok(args)
            })();
            match result {
                Ok(arguments) => {
                    commands.spawn(CaptureRequest::from((
                        entity,
                        Purpose::from(PurposeKind::Notary),
                        checkout,
                        settings,
                        "xcrun",
                        arguments,
                    )));
                    *phase = Phase::NotaryReceipt;
                }
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(super::state::Failed(Failure::from(error)));
                }
            }
        } else {
            for (receipt, owner, purpose, output) in &outputs {
                if owner.0 != entity
                    || !(purpose.kind == PurposeKind::Notary && purpose.entity.is_none())
                {
                    continue;
                };
                let receipt_value: Result<serde_json::Value, _> =
                    serde_json::from_slice(&output.0.stdout);
                if receipt_value.ok().is_some_and(|value| {
                    value.get("status").and_then(serde_json::Value::as_str) == Some("Accepted")
                }) {
                    *phase = Phase::Staple;
                } else {
                    commands
                        .entity(entity)
                        .insert(super::state::Failed(Failure::from(
                            "Notarization did not accept the app",
                        )));
                }
                commands.entity(receipt).despawn();
            }
        }
    }
}

fn staple(
    mut requests: Query<(Entity, &Scope, &mut Phase), super::queries::ActiveRequest>,
    contexts: Query<CheckoutSettings>,
    bundles: Query<&Bundle>,
    pending: Query<&Owner, super::queries::PendingFilter>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase) in &mut requests {
        if *phase != Phase::Staple || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let (Ok(CheckoutSettingsItem { checkout, settings }), Ok(bundle)) =
            (contexts.get(scope.context), bundles.get(entity))
        else {
            continue;
        };
        commands.spawn(CaptureRequest::from((
            entity,
            Purpose::from(PurposeKind::Copy),
            checkout,
            settings,
            "xcrun",
            vec![
                "stapler".into(),
                "staple".into(),
                bundle.0.clone().into_os_string(),
            ],
        )));
        *phase = Phase::Assess;
    }
}

fn assess(
    mut requests: Query<(Entity, &Scope, &mut Phase), super::queries::ActiveRequest>,
    contexts: Query<CheckoutSettings>,
    bundles: Query<&Bundle>,
    pending: Query<&Owner, super::queries::PendingFilter>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase) in &mut requests {
        if !matches!(*phase, Phase::Assess | Phase::NotaryCleanup)
            || pending.iter().any(|owner| owner.0 == entity)
        {
            continue;
        };
        let (Ok(CheckoutSettingsItem { checkout, settings }), Ok(bundle)) =
            (contexts.get(scope.context), bundles.get(entity))
        else {
            continue;
        };
        if *phase == Phase::Assess {
            commands.spawn(CaptureRequest::from((
                entity,
                Purpose::from(PurposeKind::Copy),
                checkout,
                settings,
                "spctl",
                vec![
                    "--assess".into(),
                    "--type".into(),
                    "execute".into(),
                    bundle.0.clone().into_os_string(),
                ],
            )));
            *phase = Phase::NotaryCleanup;
        } else {
            commands.spawn(CaptureRequest::from((
                entity,
                Purpose::from(PurposeKind::Copy),
                checkout,
                settings,
                "rm",
                vec![bundle.0.with_extension("notarize.zip").into_os_string()],
            )));
            *phase = Phase::Done;
        }
    }
}

fn complete_callbacks(
    requests: Query<(Entity, &Phase), With<Before>>,
    pending: Query<&Owner, super::queries::PendingFilter>,
    mut commands: Commands,
) {
    for (entity, phase) in &requests {
        if *phase == Phase::Done && !pending.iter().any(|owner| owner.0 == entity) {
            commands.entity(entity).insert(Complete);
        }
    }
}

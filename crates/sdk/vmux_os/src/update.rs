use std::fmt::Write as _;
use std::hint;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use sha2::{Digest, Sha256};

pub use minisign::{MinisignPublicKey, MinisignSignature, MinisignVerification, VerifiedMinisign};
pub use model::{
    AvailableUpdate, CheckUpdateRequest, UpdateArtifact, UpdateArtifactVerified, UpdateAvailable,
    UpdateChannel, UpdateCheckFailed, UpdateConfig, UpdateManifest, UpdateManifestReceived,
    UpdatePhase, UpdateState, UpdateTarget, UpdateUpToDate, UpdateVerificationFailed,
    VerifyStagedArtifactRequest,
};

mod check;
mod minisign;
mod model;

pub struct UpdatePlugin;

impl Plugin for UpdatePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<CheckUpdateRequest>()
            .add_message::<UpdateManifestReceived>()
            .add_message::<UpdateCheckFailed>()
            .add_message::<UpdateAvailable>()
            .add_message::<UpdateUpToDate>()
            .add_message::<VerifyStagedArtifactRequest>()
            .add_message::<UpdateArtifactVerified>()
            .add_message::<UpdateVerificationFailed>()
            .configure_sets(
                Update,
                (UpdateSet::Request, UpdateSet::Evaluate, UpdateSet::Verify).chain(),
            )
            .add_plugins(check::CheckPlugin)
            .add_systems(Update, inspect_staged.in_set(UpdateSet::Verify));
        if app
            .world_mut()
            .query_filtered::<Entity, With<UpdateConfig>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("Update config"), UpdateConfig::default()));
        }
        if app
            .world_mut()
            .query_filtered::<Entity, With<UpdateState>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("Update state"), UpdateState::default()));
        }
    }
}

#[vmux_ecs::system_set]
pub enum UpdateSet {
    Request,
    Evaluate,
    Verify,
}

fn inspect_staged(
    mut requests: MessageReader<VerifyStagedArtifactRequest>,
    config: Single<&UpdateConfig>,
    mut state: Single<&mut UpdateState>,
    mut verified: MessageWriter<UpdateArtifactVerified>,
    mut failed: MessageWriter<UpdateVerificationFailed>,
    mut commands: Commands,
) {
    let valid_hex = |value: &str| {
        value.len() == 64
            && value
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    };
    let ct_eq = |left: &str, right: &str| {
        let mut diff = u8::from(left.len() != right.len());
        for (&lhs, &rhs) in left.as_bytes().iter().zip(right.as_bytes()) {
            diff |= lhs ^ rhs;
        }
        hint::black_box(diff) == 0
    };
    for request in requests.read() {
        let outcome = (|| -> Result<(String, String), String> {
            let Some(selected) = state.available.as_ref() else {
                return Err("no update is currently selected for verification".to_string());
            };
            if selected.version.trim().is_empty() {
                return Err("selected update has an empty version".to_string());
            }
            let selected_sha256 = selected.artifact.sha256.as_str();
            if !valid_hex(selected_sha256) {
                return Err(format!(
                    "selected update artifact SHA-256 must be 64 lowercase hex characters: '{selected_sha256}'"
                ));
            }
            if !valid_hex(&request.expected_sha256) {
                return Err(format!(
                    "expected SHA-256 must be 64 lowercase hex characters: '{}'",
                    request.expected_sha256
                ));
            }
            if !ct_eq(&request.expected_sha256, selected_sha256) {
                return Err(format!(
                    "expected SHA-256 '{}' does not match selected update '{}' artifact SHA-256 '{selected_sha256}'",
                    request.expected_sha256, selected.version
                ));
            }
            let digest = Sha256::digest(&request.payload);
            let mut actual_hex = String::with_capacity(64);
            for byte in digest {
                let _ = write!(&mut actual_hex, "{byte:02x}");
            }
            if !ct_eq(&actual_hex, selected_sha256) {
                return Err(format!(
                    "SHA-256 digest mismatch: expected '{selected_sha256}', got '{actual_hex}'"
                ));
            }
            let raw_key = config.public_key.trim();
            if raw_key.is_empty() {
                return Err("update public key is not configured".to_string());
            }
            let public_key = MinisignPublicKey::try_from(raw_key)
                .map_err(|error| format!("invalid Minisign public key: {error}"))?;
            let signature = MinisignSignature::try_from(request.signature.trim())
                .map_err(|error| format!("invalid Minisign signature: {error}"))?;
            VerifiedMinisign::try_from(MinisignVerification {
                public_key: &public_key,
                signature: &signature,
                payload: &request.payload,
                allow_legacy: false,
            })
            .map_err(|error| format!("Minisign signature verification failed: {error}"))?;
            Ok((selected.version.clone(), actual_hex))
        })();
        match outcome {
            Ok((version, sha256)) => {
                state.phase = UpdatePhase::Verified;
                state.last_error = None;
                let event = UpdateArtifactVerified { version, sha256 };
                verified.write(event.clone());
                commands.trigger(event);
            }
            Err(reason) => {
                state.phase = UpdatePhase::Failed;
                state.last_error = Some(reason.clone());
                failed.write(UpdateVerificationFailed { reason });
            }
        }
    }
}

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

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
mod verify;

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
            .add_plugins((check::CheckPlugin, verify::VerifyPlugin));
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

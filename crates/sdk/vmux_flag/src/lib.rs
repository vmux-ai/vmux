use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

pub use model::{
    CONTEXT_ACCOUNT_ID, CONTEXT_APP_VERSION, CONTEXT_ARCH, CONTEXT_BUILD_PROFILE, CONTEXT_CHANNEL,
    CONTEXT_INSTALLATION_ID, CONTEXT_OS, CONTEXT_PLAN, ENV_VAR, FlagContext, FlagDefinition,
    FlagEnvOverrides, FlagIndex, FlagKey, FlagKind, FlagLocalOverrides, FlagParseError, FlagSource,
    FlagState, FlagValue,
};
pub use query::Flags;
pub use requests::{
    ApplyFlagSnapshotRequest, ClearLocalFlagOverrideRequest, FlagChanged, FlagExposure,
    RecordFlagExposureRequest, RegisterFlagRequest, SetLocalFlagOverrideRequest,
};
pub use rules::{
    AttributeCondition, CloudFlagRule, FlagCloudSnapshot, MatchOperator, RolloutRule, TargetingRule,
};

mod evaluation;
mod lifecycle;
mod model;
mod query;
mod requests;
mod rules;

#[vmux_ecs::system_set]
pub enum FlagSet {
    Register,
    Evaluate,
    Notify,
}

pub struct FlagPlugin;

impl Plugin for FlagPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FlagEnvOverrides>()
            .init_resource::<FlagLocalOverrides>()
            .init_resource::<FlagCloudSnapshot>()
            .init_resource::<FlagContext>()
            .init_resource::<FlagIndex>()
            .add_message::<RegisterFlagRequest>()
            .add_message::<SetLocalFlagOverrideRequest>()
            .add_message::<ClearLocalFlagOverrideRequest>()
            .add_message::<ApplyFlagSnapshotRequest>()
            .add_message::<RecordFlagExposureRequest>()
            .add_message::<FlagChanged>()
            .add_message::<FlagExposure>()
            .configure_sets(
                Update,
                (FlagSet::Register, FlagSet::Evaluate, FlagSet::Notify).chain(),
            )
            .add_systems(
                Update,
                (
                    ApplyDeferred
                        .after(FlagSet::Register)
                        .before(FlagSet::Evaluate),
                    ApplyDeferred
                        .after(FlagSet::Evaluate)
                        .before(FlagSet::Notify),
                ),
            )
            .add_plugins((
                lifecycle::FlagLifecyclePlugin,
                evaluation::FlagEvaluationPlugin,
            ));
    }
}

#[cfg(feature = "ecs")]
use bevy_app::{App, Plugin, Update};
#[cfg(feature = "ecs")]
use bevy_ecs::prelude::*;

#[cfg(feature = "ecs")]
pub use model::FlagIndex;
pub use model::{
    CONTEXT_ACCOUNT_ID, CONTEXT_APP_VERSION, CONTEXT_ARCH, CONTEXT_BUILD_PROFILE, CONTEXT_CHANNEL,
    CONTEXT_INSTALLATION_ID, CONTEXT_OS, CONTEXT_PLAN, ENV_VAR, FlagClass, FlagContext,
    FlagDefinition, FlagEnvOverrides, FlagError, FlagKey, FlagKind, FlagLifecycle,
    FlagLocalOverrides, FlagOfflinePolicy, FlagParseError, FlagSource, FlagState, FlagType,
    FlagValue,
};
#[cfg(feature = "ecs")]
pub use query::Flags;
#[cfg(feature = "ecs")]
pub use requests::{
    ApplyFlagSnapshotRequest, ClearLocalFlagOverrideRequest, FlagChanged, FlagExposure,
    FlagOverrideFailed, RecordFlagExposureRequest, RegisterFlagRequest,
    SetLocalFlagOverrideRequest,
};
pub use rules::{
    AttributeCondition, CloudFlagRule, FlagCloudSnapshot, MatchOperator, RolloutRule, TargetingRule,
};
#[cfg(feature = "ecs")]
pub use runtime::{
    Changed, Current, Decided, Definition, DevelopmentOverride, EvaluationFailure, Failure,
    FlagDeclarations, Generation, InstallationScope, Now, OverridePolicy, Provider, ProviderBundle,
    Receive, RefreshFailed, ReleaseProvider, RuntimePlugin, Set, SnapshotAccepted, Tick,
};
#[cfg(feature = "sync")]
pub use sync::{FlagOverrideStore, FlagOverrideSyncPlugin, FlagOverrideSyncSet};

#[cfg(feature = "cache")]
pub mod cache;
#[cfg(feature = "cache")]
mod cache_document;
#[cfg(feature = "ecs")]
pub mod clock;
#[cfg(feature = "ecs")]
mod evaluation;
#[cfg(feature = "cache")]
pub mod experiment;
pub mod flag;
#[cfg(feature = "http")]
pub mod http;
#[cfg(feature = "cache")]
pub mod inspection;
#[cfg(feature = "ecs")]
mod lifecycle;
mod model;
#[cfg(feature = "ecs")]
mod query;
#[cfg(feature = "ecs")]
mod requests;
mod rules;
#[cfg(feature = "ecs")]
mod runtime;
pub mod serde_map;
pub mod snapshot;
#[cfg(feature = "cache")]
mod storage;
#[cfg(feature = "sync")]
mod sync;

#[cfg(feature = "ecs")]
#[vmux_ecs::system_set]
pub enum FlagSet {
    Register,
    Evaluate,
    Notify,
}

#[cfg(feature = "ecs")]
pub struct FlagPlugin;

#[cfg(feature = "ecs")]
impl Plugin for FlagPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FlagEnvOverrides>()
            .init_resource::<FlagLocalOverrides>()
            .init_resource::<FlagCloudSnapshot>()
            .init_resource::<FlagContext>()
            .init_resource::<FlagIndex>()
            .init_resource::<model::LocalOverrideDirty>()
            .add_message::<RegisterFlagRequest>()
            .add_message::<SetLocalFlagOverrideRequest>()
            .add_message::<ClearLocalFlagOverrideRequest>()
            .add_message::<ApplyFlagSnapshotRequest>()
            .add_message::<RecordFlagExposureRequest>()
            .add_message::<FlagChanged>()
            .add_message::<FlagExposure>()
            .add_message::<FlagOverrideFailed>()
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
        #[cfg(feature = "sync")]
        app.add_plugins(FlagOverrideSyncPlugin);
    }
}

#[cfg(feature = "ecs")]
use bevy_app::{App, Plugin, Update};
#[cfg(feature = "ecs")]
use bevy_ecs::prelude::*;

#[cfg(feature = "manifest-gate")]
pub use manifest_gate::{
    GatedSurface, GatedSurfaceKind, ManifestCapabilityGate, ManifestFlagGatePlugin,
    ManifestFlagGateSet, ManifestGateIndex, ManifestGates,
};
#[cfg(feature = "ecs")]
pub use model::Index;
pub use model::{
    CONTEXT_ACCOUNT_ID, CONTEXT_APP_VERSION, CONTEXT_ARCH, CONTEXT_BUILD_PROFILE, CONTEXT_CHANNEL,
    CONTEXT_INSTALLATION_ID, CONTEXT_OS, CONTEXT_PLAN, Context, ENV_VAR, EnvOverrides, FlagClass,
    FlagError, FlagLifecycle, FlagOfflinePolicy, FlagParseError, FlagType, Key, Kind,
    LocalOverrides, ManifestFlagDefinition, Source, Spec, State, Value,
};
#[cfg(feature = "ecs")]
pub use query::Flags;
#[cfg(feature = "ecs")]
pub use requests::{
    ApplyFlagSnapshotRequest, ClearLocalFlagOverrideRequest, Exposure, OverrideFailed,
    RecordFlagExposureRequest, RegisterFlagRequest, SetLocalFlagOverrideRequest, ValueChanged,
};
pub use rules::{
    AttributeCondition, CloudFlagRule, CloudSnapshot, MatchOperator, RolloutRule, TargetingRule,
};
#[cfg(feature = "ecs")]
pub use runtime::{
    Changed, Current, Decided, Definition, DevelopmentOverride, EvaluationFailure, Failure,
    FlagDeclarations, Generation, InstallationScope, Now, OverridePolicy, Provider, ProviderBundle,
    Receive, RefreshFailed, ReleaseProvider, RuntimePlugin, Set, SnapshotAccepted, Tick,
};
#[cfg(feature = "sync")]
pub use sync::{FlagOverrideSyncPlugin, FlagOverrideSyncSet, OverrideStore};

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
#[cfg(feature = "manifest-gate")]
pub mod manifest_gate;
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
#[derive(Component)]
struct FlagRuntime;

#[cfg(feature = "ecs")]
pub struct FlagPlugin;

#[cfg(feature = "ecs")]
impl Plugin for FlagPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Index>()
            .add_message::<RegisterFlagRequest>()
            .add_message::<SetLocalFlagOverrideRequest>()
            .add_message::<ClearLocalFlagOverrideRequest>()
            .add_message::<ApplyFlagSnapshotRequest>()
            .add_message::<RecordFlagExposureRequest>()
            .add_message::<ValueChanged>()
            .add_message::<Exposure>()
            .add_message::<OverrideFailed>()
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
        let world = app.world_mut();
        let runtime = world
            .query_filtered::<Entity, With<FlagRuntime>>()
            .iter(world)
            .next()
            .unwrap_or_else(|| world.spawn((Name::new("Flag runtime"), FlagRuntime)).id());
        if world.query::<&EnvOverrides>().iter(world).next().is_none() {
            world.entity_mut(runtime).insert(EnvOverrides::default());
        }
        if world
            .query::<&LocalOverrides>()
            .iter(world)
            .next()
            .is_none()
        {
            world.entity_mut(runtime).insert(LocalOverrides::default());
        }
        if world.query::<&CloudSnapshot>().iter(world).next().is_none() {
            world.entity_mut(runtime).insert(CloudSnapshot::default());
        }
        if world.query::<&Context>().iter(world).next().is_none() {
            world.entity_mut(runtime).insert(Context::default());
        }
        if world
            .query::<&model::LocalOverrideDirty>()
            .iter(world)
            .next()
            .is_none()
        {
            world
                .entity_mut(runtime)
                .insert(model::LocalOverrideDirty::default());
        }
        #[cfg(feature = "sync")]
        app.add_plugins(FlagOverrideSyncPlugin);
    }
}

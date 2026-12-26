pub use account::{AccountPlugin, Set};
pub use catalog::{
    DirectoryObservation, Error, Loaded, Location, ReadCompleted, ReadRequest, RetryRequest, Root,
    RootBundle, Selection,
};
pub use connection::{
    Authorization, CancelConnectRequest, CloudAvailable, ConnectRequest, Connection,
    ConnectionError, DisconnectRequest, Disconnecting, Phase, Server,
};
pub use flag_registry::{ACCOUNT_CLOUD_FLAG, PROFILE_SYNC_FLAG};
pub use mutations::{
    Commit, CreateRequest, LinkRequest, MutationCompleted, RenameRequest, SyncRequest,
    WriteCompleted, WriteFailure, WriteRequest,
};
pub use profile::{Account, Binding, BindingState, Owner, Profile, SyncEnabled};
pub use profile::{Failure, FailureKind};

#[cfg(feature = "cloud")]
pub use availability::AccountCloudToggle;
#[cfg(all(feature = "profile-binding", not(target_os = "ios")))]
pub use profile_binding::ProfileBindingPlugin;
#[cfg(feature = "cloud")]
pub use relay::{RelayAssertion, RelayAssertionUnavailable, RelayAssertions};

#[cfg(feature = "profile-sync")]
pub use sync::{CheckpointChange, ExpectedScope, Origin as SyncOrigin, Pending as ProfileOutbox};
#[cfg(feature = "profile-sync")]
pub use sync_runtime::{
    Conflict, ImportRequest, KeepLocalRequest, RemoteDeleted, RemoteProfile, RemoteRevision,
    SyncProjection, SyncedRevision, UseRemoteRequest,
};

#[vmux_feature::manifest("../vmux.ron")]
pub struct Feature;

mod account;
#[cfg(feature = "cloud")]
mod availability;
mod catalog;
mod connection;
mod flag_registry;
mod mutations;
#[cfg(any(feature = "local", feature = "cloud", feature = "feature-flags"))]
mod platform;
mod profile;
#[cfg(any(feature = "local", feature = "release-flags"))]
mod storage;
#[cfg(any(feature = "cloud", all(test, feature = "local")))]
mod wire;

#[cfg(feature = "local")]
pub mod local;
#[cfg(all(feature = "profile-binding", not(target_os = "ios")))]
mod profile_binding;

#[cfg(feature = "cloud")]
pub mod cloud;
#[cfg(feature = "cloud")]
pub mod control;
#[cfg(feature = "release-flags")]
pub mod flags;
#[cfg(feature = "cloud")]
pub mod relay;

#[cfg(feature = "cloud")]
mod sync;

#[cfg(feature = "profile-sync")]
mod sync_runtime;

use bevy_app::{App, Plugin};
use bevy_ecs::schedule::SystemSet;

pub use connection::{DisconnectRequest, PairLinkChanged, PairRequest, ScanRequest};
pub(crate) use domain::MobileDomainPlugin;
pub use driver::logs::Logs;
pub(crate) use driver::{quic, remote};
pub use host::{MobileHost, MountLease};
pub use lifecycle::LifecycleGuard;
pub use presentation::{
    MobileAuthStage, MobileConnectionUiState, MobileScreenRoute, MobileSessionUiState,
};
pub use runtime::RuntimeHandle;
pub use session::{CloseTeam, LeaveScreen, OpenSession, OpenTeam, RestartSession};

mod actions;
mod catalog;
mod connection;
mod credentials;
mod domain;
mod driver;
mod host;
mod io;
mod lifecycle;
mod presentation;
mod qr_scanner;
mod runtime;
mod session;
mod stream;
#[cfg(test)]
mod tests;
mod transition;

pub struct MobileHostPlugin;

impl Plugin for MobileHostPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((MobileDomainPlugin, io::MobileIoPlugin));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct AdmitSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct InvalidateSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct CollectSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct MaterializeSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct DecideSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct SubmitSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ProjectSet;

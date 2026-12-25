use bevy_ecs::schedule::SystemSet;

pub use connection::{
    CancelScan, DisconnectRequest, PairLinkChanged, PairRequest, ScanCanceled, ScanCompleted,
    ScanOpened, ScanRequest, ScanTicket,
};
pub use domain::RemoteClientDomainPlugin;
pub use host::{MobileHost, MountLease};
pub use io::RemoteClientIoPlugin;
pub use presentation::{
    MobileAuthStage, MobileConnectionUiState, MobileScreenRoute, MobileSessionUiState,
};
pub use runtime::{MountId, RuntimeHandle, RuntimePlugin};
pub use session::{
    CloseTeam, LeaveScreen, LeaveSession, MobileRoute, OpenSession, OpenTeam, RestartSession,
    SessionClosed, SessionOpened,
};
pub use vmux_widget::nav::{
    DeclareTab, GoBack, NavigationPlugin, NavigationSet, NavigationSnapshot, PopToRoot, PushRoute,
};

mod actions;
mod catalog;
mod connection;
pub(crate) mod credentials;
mod domain;
mod host;
mod io;
mod presentation;
mod runtime;
mod session;
mod stream;
#[cfg(test)]
mod tests;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AdmitSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InvalidateSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CollectSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MaterializeSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MaterializeAdoptSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MaterializeCatalogSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DecideSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SubmitSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProjectSet;

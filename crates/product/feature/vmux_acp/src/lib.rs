#![allow(clippy::too_many_arguments, clippy::type_complexity)]

#[cfg(feature = "approvals")]
pub use approval::{ApprovalPlugin, Grant, Grants, Remember, ScopeRequest, Scoped};
#[cfg(all(feature = "app", not(target_os = "ios")))]
pub use host::AcpPlugin;
#[cfg(all(feature = "service", not(target_os = "ios")))]
pub use service::AcpServicePlugin;
#[cfg(all(feature = "app", not(target_os = "ios")))]
pub use session::AcpSessionId;
#[cfg(all(any(feature = "app", feature = "service"), not(target_os = "ios")))]
pub use settings::{AcpAgentConfig, AgentSettings, AgentSettingsPlugin};

#[cfg(all(feature = "app", not(target_os = "ios")))]
#[vmux_feature::manifest("feature.ron")]
pub(crate) struct Feature;

#[cfg(all(feature = "service", not(target_os = "ios")))]
mod acp;
#[cfg(feature = "approvals")]
pub mod approval;
#[cfg(all(any(feature = "app", feature = "service"), not(target_os = "ios")))]
mod driver;
#[cfg(all(feature = "app", not(target_os = "ios")))]
mod host;
#[cfg(all(any(feature = "app", feature = "service"), not(target_os = "ios")))]
mod platform;
#[cfg(all(feature = "app", not(target_os = "ios")))]
mod policy;
#[cfg(all(feature = "service", not(target_os = "ios")))]
mod remote;
#[cfg(all(feature = "service", not(target_os = "ios")))]
mod remote_broker;
#[cfg(all(feature = "service", not(target_os = "ios")))]
mod remote_media;
#[cfg(all(feature = "service", not(target_os = "ios")))]
mod service;
#[cfg(all(feature = "app", not(target_os = "ios")))]
mod session;
#[cfg(all(any(feature = "app", feature = "service"), not(target_os = "ios")))]
pub mod settings;

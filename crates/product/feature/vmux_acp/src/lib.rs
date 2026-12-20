#![allow(clippy::too_many_arguments, clippy::type_complexity)]

#[cfg(feature = "approvals")]
pub use approval::{ApprovalPlugin, Grant, Grants, Remember, ScopeRequest, Scoped};
#[cfg(all(host, feature = "app"))]
pub use host::AcpPlugin;
#[cfg(all(host, feature = "service"))]
pub use service::AcpServicePlugin;
#[cfg(all(host, feature = "app"))]
pub use session::AcpSessionId;
#[cfg(all(host, any(feature = "app", feature = "service")))]
pub use settings::{AcpAgentConfig, AgentSettings, AgentSettingsPlugin};

#[cfg(all(host, feature = "app"))]
#[vmux_feature::manifest("feature.ron")]
pub(crate) struct Feature;

#[cfg(all(host, feature = "service"))]
mod acp;
#[cfg(feature = "approvals")]
pub mod approval;
#[cfg(all(host, any(feature = "app", feature = "service")))]
mod driver;
#[cfg(all(host, feature = "app"))]
mod host;
#[cfg(all(host, feature = "app"))]
mod policy;
#[cfg(all(host, feature = "service"))]
mod remote;
#[cfg(all(host, feature = "service"))]
mod remote_broker;
#[cfg(all(host, feature = "service"))]
mod remote_media;
#[cfg(all(host, feature = "service"))]
mod service;
#[cfg(all(host, feature = "app"))]
mod session;
#[cfg(all(host, any(feature = "app", feature = "service")))]
pub mod settings;

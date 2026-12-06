#[cfg(all(host, feature = "service"))]
pub(crate) mod acp;
#[cfg(all(host, feature = "app"))]
pub(crate) mod approval;
#[cfg(all(host, feature = "service"))]
pub(crate) mod broker;
#[cfg(all(host, feature = "service"))]
pub(crate) mod catalog;
#[cfg(all(host, feature = "app"))]
pub(crate) mod codex;
#[cfg(all(host, feature = "app"))]
pub(crate) mod conversation;
#[cfg(all(host, any(feature = "app", feature = "service")))]
pub(crate) mod fs;
#[cfg(all(host, feature = "app"))]
pub(crate) mod mcp;
#[cfg(all(host, feature = "app"))]
pub(crate) mod package;
#[cfg(all(host, feature = "service"))]
pub(crate) mod remote;
#[cfg(all(host, feature = "service"))]
pub(crate) mod remote_file;
#[cfg(all(host, feature = "service"))]
pub(crate) mod remote_task;
#[cfg(all(host, feature = "service"))]
pub(crate) mod service;
#[cfg(all(host, feature = "service"))]
mod service_connection;

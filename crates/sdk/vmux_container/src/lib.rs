#[cfg(feature = "host")]
use bevy_app::{App, Plugin};
#[cfg(feature = "host")]
use bevy_ecs::prelude::{Component, Entity, Message};
use rkyv::{Archive, Deserialize as RkyvDeserialize, Serialize as RkyvSerialize};
use serde::{Deserialize, Serialize};

pub use explorer::{
    HttpHistoryRow, HttpRequestTab, HttpResponseTab, HttpSnapshot, LogFilter, LogHighlightPattern,
    SqlHistoryRow, SqlSnapshot, SqlTableSchema,
};
#[cfg(feature = "host")]
pub use host::{HttpSession, Session, SqlSession};
#[cfg(feature = "host")]
pub use platform::EnvConfig;

pub mod explorer;

#[cfg(feature = "host")]
mod cli;
#[cfg(feature = "host")]
mod control;
#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
mod inventory;
#[cfg(feature = "host")]
mod platform;
#[cfg(feature = "host")]
mod storage;
#[cfg(feature = "ui")]
pub mod ui;

#[cfg(feature = "host")]
#[derive(Clone, Copy, Debug)]
pub struct ContainerPlugin {
    pub host: bool,
    pub cli: bool,
}

#[cfg(feature = "host")]
impl Default for ContainerPlugin {
    fn default() -> Self {
        Self {
            host: true,
            cli: false,
        }
    }
}

#[cfg(feature = "host")]
impl Plugin for ContainerPlugin {
    fn build(&self, app: &mut App) {
        if self.host {
            app.add_plugins(host::HostPlugin);
        }
        if self.cli {
            app.add_plugins(cli::CliPlugin);
        }
    }
}

#[cfg_attr(feature = "host", derive(Component))]
#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
pub struct Snapshot {
    pub supported: bool,
    pub running: bool,
    pub ready: bool,
    pub busy: bool,
    pub phase: String,
    pub data_directory: String,
    pub shared_directory: String,
    pub cpus: u8,
    pub memory_mib: u32,
    pub socket: String,
    pub error: String,
    pub logs: String,
    pub inventory_ready: bool,
    pub inventory_error: String,
    pub engine_revision: u64,
    pub inventory_revision: u64,
    pub containers: Vec<Entry>,
    pub log_id: String,
    pub container_logs: String,
    pub container_log_error: String,
    pub container_logs_ready: bool,
    pub configuration_revision: u64,
    pub starting: bool,
    pub stopping: bool,
    pub control_revision: u64,
    pub control_error: String,
}

#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub image: String,
    pub state: String,
    pub status: String,
    pub project: String,
    pub service: String,
    pub ports: Vec<Port>,
}

#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
pub struct Port {
    pub host: u16,
    pub guest: u16,
    pub protocol: String,
}

#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
pub enum ChangeOperation {
    Start,
    Stop,
    Restart,
    Remove,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartEngineRequest {
    pub target: Entity,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct StopEngineRequest {
    pub target: Entity,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadEngineLogsRequest {
    pub target: Entity,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ConfigureEngineRequest {
    pub target: Entity,
    pub shared_directory: String,
    pub cpus: u8,
    pub memory_mib: u32,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct InspectRequest {
    pub target: Entity,
    pub id: String,
    pub logs: bool,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct StartContainersRequest {
    pub target: Entity,
    pub ids: Vec<String>,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct StopContainersRequest {
    pub target: Entity,
    pub ids: Vec<String>,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RestartContainersRequest {
    pub target: Entity,
    pub ids: Vec<String>,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RemoveContainersRequest {
    pub target: Entity,
    pub ids: Vec<String>,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct LogFilterRequest {
    pub target: Entity,
    pub pattern: String,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct HttpDraftRequest {
    pub target: Entity,
    pub method: String,
    pub url: String,
    pub headers_text: String,
    pub body: String,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct HttpSendRequest {
    pub target: Entity,
    pub method: String,
    pub url: String,
    pub headers_text: String,
    pub body: String,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct HttpTabRequest {
    pub target: Entity,
    pub request_tab: Option<HttpRequestTab>,
    pub response_tab: Option<HttpResponseTab>,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SqlDraftRequest {
    pub target: Entity,
    pub connection: String,
    pub query: String,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SqlRunRequest {
    pub target: Entity,
    pub connection: String,
    pub query: String,
}

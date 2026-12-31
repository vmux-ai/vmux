use crate::DeviceId;
use serde::{Deserialize, Serialize};

pub use error::QuicEndpointError;

pub mod endpoint;
mod error;
#[cfg(feature = "quic-server")]
pub mod server;

pub mod tunnel;

pub const ALPN: &[u8] = b"vmux/11";

pub const PROBE_ALPN: &[u8] = b"vmux-probe/1";

pub const FRAME_VERSION: u8 = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Protocol {
    Transport,
    Session,
    Relay,
    Account,
    Unknown(u8),
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct MessageType(pub u16);

impl MessageType {
    pub const CLIENT_SETUP: Self = Self(0x0100);
    pub const SESSION_ACCEPTED: Self = Self(0x0101);
    pub const CONTROL_REQUEST: Self = Self(0x0102);
    pub const CONTROL_RESPONSE: Self = Self(0x0103);
    pub const SESSION_EVENTS: Self = Self(0x0104);
    pub const SESSION_EVENT: Self = Self(0x0105);

    pub const RELAY_SETUP: Self = Self(0x0200);
    pub const RELAY_ACCEPTED: Self = Self(0x0201);

    pub const ACCOUNT_REQUEST: Self = Self(0x0300);
    pub const ACCOUNT_RESPONSE: Self = Self(0x0301);
}

impl From<MessageType> for Protocol {
    fn from(message_type: MessageType) -> Self {
        match (message_type.0 >> 8) as u8 {
            0x00 => Self::Transport,
            0x01 => Self::Session,
            0x02 => Self::Relay,
            0x03 => Self::Account,
            other => Self::Unknown(other),
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct ClientSetup {
    pub client_id: DeviceId,
    pub credential: ClientCredential,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "kind", content = "token", rename_all = "snake_case")]
pub enum ClientCredential {
    Pairing(String),
    Device(String),
}

impl AsRef<str> for ClientCredential {
    fn as_ref(&self) -> &str {
        match self {
            Self::Pairing(token) | Self::Device(token) => token,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct SessionAccepted {
    pub device_token: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Accepted {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum CloseCode {
    Normal = 0,
    Unauthorized = 2,
    RemoteDisabled = 3,
    ProtocolError = 4,
    NoSuchDesktop = 5,
    AtCapacity = 6,
    Unentitled = 7,
}

impl From<CloseCode> for u32 {
    fn from(code: CloseCode) -> Self {
        code as Self
    }
}

impl TryFrom<u32> for CloseCode {
    type Error = ();

    fn try_from(code: u32) -> Result<Self, Self::Error> {
        match code {
            0 => Ok(Self::Normal),
            2 => Ok(Self::Unauthorized),
            3 => Ok(Self::RemoteDisabled),
            4 => Ok(Self::ProtocolError),
            5 => Ok(Self::NoSuchDesktop),
            6 => Ok(Self::AtCapacity),
            7 => Ok(Self::Unentitled),
            _ => Err(()),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PeerRole {
    Desktop,
    Client,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct RelaySetup {
    pub device_id: DeviceId,
    pub role: PeerRole,
    pub token: String,
}

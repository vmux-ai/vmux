use std::fmt;
use std::str::FromStr;

#[cfg(feature = "bevy")]
use bevy_ecs::component::Component;

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
#[cfg_attr(feature = "bevy", derive(Component))]
pub struct ProcessId(pub [u8; 16]);

impl Default for ProcessId {
    fn default() -> Self {
        Self(*uuid::Uuid::new_v4().as_bytes())
    }
}

impl From<uuid::Uuid> for ProcessId {
    fn from(value: uuid::Uuid) -> Self {
        Self(*value.as_bytes())
    }
}

impl From<ProcessId> for uuid::Uuid {
    fn from(id: ProcessId) -> Self {
        Self::from_bytes(id.0)
    }
}

impl fmt::Display for ProcessId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", uuid::Uuid::from(*self))
    }
}

impl FromStr for ProcessId {
    type Err = uuid::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self::from(uuid::Uuid::parse_str(s)?))
    }
}

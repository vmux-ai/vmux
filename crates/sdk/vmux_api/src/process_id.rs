use std::fmt;
use std::str::FromStr;

#[cfg(bevy_linked)]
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
#[cfg_attr(bevy_linked, derive(Component))]
pub struct ProcessId(pub [u8; 16]);

impl Default for ProcessId {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcessId {
    pub fn new() -> Self {
        Self(*uuid::Uuid::new_v4().as_bytes())
    }

    pub fn from_uuid(u: uuid::Uuid) -> Self {
        Self(*u.as_bytes())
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
        Ok(Self::from_uuid(uuid::Uuid::parse_str(s)?))
    }
}

#[cfg(test)]
mod tests {
    use rkyv::rancor;

    use super::*;

    #[test]
    fn process_id_rkyv_roundtrip() {
        let original = ProcessId::new();
        let bytes = rkyv::to_bytes::<rancor::Error>(&original).expect("serialize");
        let recovered = rkyv::from_bytes::<ProcessId, rancor::Error>(&bytes).expect("deserialize");
        assert_eq!(original, recovered);
    }

    #[test]
    fn process_id_display_and_parse_roundtrip() {
        let original = ProcessId::new();
        let s = original.to_string();
        let parsed: ProcessId = s.parse().expect("parse");
        assert_eq!(original, parsed);
    }
}

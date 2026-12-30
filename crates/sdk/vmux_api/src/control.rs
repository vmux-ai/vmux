use std::error::Error;
use std::fmt;

use serde::de;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use uuid::Uuid;

use crate::secret::ZeroizedString;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlTokenError {
    Invalid,
}

impl fmt::Display for ControlTokenError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid => formatter.write_str("invalid Control token"),
        }
    }
}

impl Error for ControlTokenError {}

#[derive(Clone, PartialEq, Eq, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
pub struct ControlToken(ZeroizedString);

impl TryFrom<String> for ControlToken {
    type Error = ControlTokenError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.is_empty()
            || value.len() > 4096
            || !value.bytes().all(|byte| byte.is_ascii_graphic())
        {
            return Err(ControlTokenError::Invalid);
        }
        Ok(Self(ZeroizedString(value)))
    }
}

impl AsRef<str> for ControlToken {
    fn as_ref(&self) -> &str {
        &self.0.0
    }
}

impl fmt::Debug for ControlToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("[redacted]")
    }
}

impl Serialize for ControlToken {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0.0)
    }
}

impl<'de> Deserialize<'de> for ControlToken {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        Self::try_from(value).map_err(de::Error::custom)
    }
}

#[derive(
    Clone,
    Debug,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub struct ControlLease {
    pub token: ControlToken,
    pub account_id: Uuid,
    pub device_id: Uuid,
    pub workspace_id: Uuid,
    pub environment: String,
    pub expires_at: u64,
}

impl From<&ControlLease> for bool {
    fn from(lease: &ControlLease) -> Self {
        let token = lease.token.as_ref();
        !token.is_empty()
            && token.len() <= 4096
            && token.bytes().all(|byte| byte.is_ascii_graphic())
            && !lease.account_id.is_nil()
            && !lease.device_id.is_nil()
            && !lease.workspace_id.is_nil()
            && !lease.environment.is_empty()
            && lease.environment.len() <= 64
            && lease.expires_at != 0
    }
}

#[derive(
    Clone, Debug, Serialize, Deserialize, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize,
)]
pub struct ControlHello {
    pub operation_id: Uuid,
    pub version: u16,
    pub installation: Uuid,
    pub environment: String,
}

#[derive(
    Clone, Debug, Serialize, Deserialize, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize,
)]
pub struct ControlReady {
    pub operation_id: Uuid,
    pub version: u16,
    pub nonce: Option<Uuid>,
    pub refusal: Option<CredentialOutcome>,
}

#[derive(
    Clone, Debug, Serialize, Deserialize, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize,
)]
pub struct CredentialOffer {
    pub operation_id: Uuid,
    pub version: u16,
    pub nonce: Uuid,
    pub installation: Uuid,
    pub source_generation: u64,
    pub source_revision: u64,
    pub lease: ControlLease,
}

#[derive(
    Clone, Debug, Serialize, Deserialize, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize,
)]
pub struct CredentialWithdraw {
    pub operation_id: Uuid,
    pub version: u16,
    pub nonce: Uuid,
    pub installation: Uuid,
    pub environment: String,
    pub source_generation: u64,
    pub source_revision: u64,
}

#[derive(
    Clone, Debug, Serialize, Deserialize, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize,
)]
pub struct CredentialReply {
    pub operation_id: Uuid,
    pub nonce: Uuid,
    pub source_generation: u64,
    pub source_revision: u64,
    pub revision: u64,
    pub outcome: CredentialOutcome,
}

#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub enum CredentialOutcome {
    Applied,
    Refused,
    Unsupported,
    Invalid,
    Expired,
    Stale,
    Unavailable,
}

#[cfg(feature = "bevy")]
#[vmux_macro::system_set]
pub struct ControlCredentialSet;

#[cfg(test)]
mod tests {
    use rkyv::rancor;
    use zeroize::Zeroize;

    use super::*;

    #[test]
    fn native_lease_json_and_archive_preserve_the_wire_contract_without_debugging_the_token() {
        let secret = "fixture-derived-control-token";
        let wire = serde_json::json!({
            "token": secret,
            "account_id": "10000000-0000-0000-0000-000000000001",
            "device_id": "10000000-0000-0000-0000-000000000002",
            "workspace_id": "10000000-0000-0000-0000-000000000003",
            "environment": "development",
            "expires_at": 1795000000u64
        });
        let lease: ControlLease = serde_json::from_value(wire.clone()).unwrap();
        assert!(bool::from(&lease));
        assert!(!format!("{lease:?}").contains(secret));
        let mut bytes = rkyv::to_bytes::<rancor::Error>(&lease).unwrap();
        let decoded = rkyv::from_bytes::<ControlLease, rancor::Error>(&bytes).unwrap();
        bytes.as_mut_slice().zeroize();
        assert_eq!(serde_json::to_value(&decoded).unwrap(), wire);
        assert!(!format!("{decoded:?}").contains(secret));
    }

    #[test]
    fn native_token_decoding_refuses_whitespace_controls_unicode_and_oversized_values() {
        for invalid in [
            String::new(),
            "two words".into(),
            "line\nbreak".into(),
            "zero\0byte".into(),
            "非ascii".into(),
            "a".repeat(4097),
        ] {
            let wire = serde_json::to_string(&invalid).unwrap();
            assert!(serde_json::from_str::<ControlToken>(&wire).is_err());
        }
    }
}

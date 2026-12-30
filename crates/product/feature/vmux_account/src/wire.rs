#[cfg(feature = "cloud")]
use serde::Deserialize;
use serde::Serialize;
#[cfg(feature = "cloud")]
use uuid::Uuid;
#[cfg(feature = "cloud")]
use vmux_api::control::ControlToken;
#[cfg(feature = "cloud")]
use vmux_ecs::record::{Receipt, Record};

#[derive(Clone, Serialize)]
pub(crate) enum Request {
    AuthorizeDevice,
    Token {
        device_code: String,
    },
    RegisterDevice {
        session_token: String,
        device_id: String,
        kind: String,
        name: String,
        public_key: String,
    },
    Challenge {
        device_id: String,
    },
    Authenticate {
        signature: String,
    },
    Account,
    #[cfg(feature = "cloud")]
    Assertion,
    #[cfg(feature = "cloud")]
    ControlAccess {
        environment: String,
    },
    #[cfg(feature = "cloud")]
    Profiles {
        after: Option<Uuid>,
    },
    #[cfg(feature = "cloud")]
    ChangeProfile(ProfileChange),
}

#[cfg(feature = "cloud")]
#[derive(Clone, Serialize)]
pub(crate) struct ProfileChange {
    pub operation_id: Uuid,
    pub id: Uuid,
    pub base_revision: u64,
    pub name: Option<String>,
}

#[cfg(feature = "cloud")]
#[derive(Clone, Deserialize)]
pub(crate) struct WireAssertion {
    pub claims: String,
    pub signature: String,
}

#[cfg(feature = "cloud")]
impl From<&WireAssertion> for Option<String> {
    fn from(assertion: &WireAssertion) -> Self {
        if assertion.claims.is_empty()
            || assertion.signature.is_empty()
            || !assertion
                .claims
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
            || !assertion
                .signature
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
        {
            return None;
        }
        Some(format!("a1.{}.{}", assertion.claims, assertion.signature))
    }
}

#[cfg(feature = "cloud")]
#[derive(Deserialize)]
pub(crate) enum Response {
    DeviceAuthorization {
        device_code: String,
        user_code: String,
        verification_uri: String,
        expires_in_seconds: u64,
        interval_seconds: u64,
    },
    AuthorizationPending,
    SlowDown,
    ExpiredToken,
    AccessDenied,
    SignedIn {
        session_token: String,
    },
    DeviceRegistered,
    RegistrationRefused,
    Challenge {
        nonce: String,
    },
    Authenticated,
    NotAuthenticated,
    Account {
        id: Uuid,
    },
    Asserted {
        assertion: WireAssertion,
        refresh_in_seconds: u64,
    },
    ControlAccess {
        token: ControlToken,
        account_id: Uuid,
        device_id: Uuid,
        workspace_id: Uuid,
        environment: String,
        expires_at: u64,
    },
    ControlRefused,
    ControlUnavailable,
    Entities {
        entities: Vec<Record>,
        next: Option<Uuid>,
    },
    Committed(Receipt),
    Conflict {
        current: Option<Record>,
    },
    ProfileRefused,
    Busy,
    Failed,
    Malformed,
}

#[cfg(feature = "cloud")]
impl TryFrom<(&Request, Self)> for Response {
    type Error = &'static str;

    fn try_from((request, response): (&Request, Self)) -> Result<Self, Self::Error> {
        let accepted = match response {
            Self::Busy | Self::Failed | Self::Malformed | Self::NotAuthenticated => true,
            _ => match request {
                Request::AuthorizeDevice => matches!(response, Self::DeviceAuthorization { .. }),
                Request::Token { .. } => matches!(
                    response,
                    Self::AuthorizationPending
                        | Self::SlowDown
                        | Self::ExpiredToken
                        | Self::AccessDenied
                        | Self::SignedIn { .. }
                ),
                Request::RegisterDevice { .. } => {
                    matches!(response, Self::DeviceRegistered | Self::RegistrationRefused)
                }
                Request::Challenge { .. } => matches!(response, Self::Challenge { .. }),
                Request::Authenticate { .. } => matches!(response, Self::Authenticated),
                Request::Account => matches!(response, Self::Account { .. }),
                Request::Assertion => matches!(response, Self::Asserted { .. }),
                Request::ControlAccess { .. } => matches!(
                    response,
                    Self::ControlAccess { .. } | Self::ControlRefused | Self::ControlUnavailable
                ),
                Request::Profiles { .. } => matches!(response, Self::Entities { .. }),
                Request::ChangeProfile(_) => matches!(
                    response,
                    Self::Committed(_) | Self::Conflict { .. } | Self::ProfileRefused
                ),
            },
        };
        if accepted {
            Ok(response)
        } else {
            Err("unexpected account response")
        }
    }
}

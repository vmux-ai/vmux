use std::str::FromStr;

use url::Url;

const RESERVED_SCHEMES: &[&str] = &[
    "http",
    "https",
    "ws",
    "wss",
    "ftp",
    "file",
    "data",
    "mailto",
    "about",
    "blob",
    "javascript",
];

struct CustomScheme<'a>(&'a str);

impl TryFrom<CustomScheme<'_>> for String {
    type Error = ();

    fn try_from(value: CustomScheme<'_>) -> Result<Self, Self::Error> {
        let scheme = value.0.trim().to_ascii_lowercase();
        let mut bytes = scheme.bytes();
        let valid = bytes.next().is_some_and(|byte| byte.is_ascii_alphabetic())
            && bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
            && !RESERVED_SCHEMES.contains(&scheme.as_str());
        valid.then_some(scheme).ok_or(())
    }
}

#[vmux_api::contract(Copy, Default, Eq)]
pub enum McpServerStatus {
    #[default]
    Available,
    Configured,
    Connected,
    AuthenticationRequired,
    Failed,
}

#[vmux_api::contract(Default, Eq)]
pub struct McpServerEntry {
    pub id: String,
    pub name: String,
    pub description: String,
    pub status: McpServerStatus,
    pub account: Option<String>,
    pub setup_url: Option<String>,
}

#[vmux_api::ui_state(Default, Eq, version = 2)]
pub struct McpServersUiState {
    pub loaded: bool,
    pub loading: bool,
    pub servers: Vec<McpServerEntry>,
    pub pending: Option<McpServerPending>,
    pub result: Option<McpServerResult>,
    pub authorization: Option<McpAuthorization>,
    pub selected: Vec<String>,
}

#[vmux_api::contract(Default, Eq)]
pub struct McpAuthorization {
    pub url: String,
    pub code: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectorSetupRoute(pub String);

#[derive(Clone, Copy, Debug)]
pub struct ConnectorSetupUrl<'a>(pub &'a ConnectorSetupRoute, pub &'a str);

impl From<ConnectorSetupUrl<'_>> for String {
    fn from(input: ConnectorSetupUrl<'_>) -> Self {
        let ConnectorSetupUrl(route, scheme) = input;
        let scheme = scheme.trim().to_ascii_lowercase();
        format!("{scheme}://tools/connectors/{}/setup", route.0)
    }
}

impl FromStr for ConnectorSetupRoute {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::try_from(value)
    }
}

impl TryFrom<&str> for ConnectorSetupRoute {
    type Error = ();

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        let parsed = Url::parse(value.trim()).map_err(|_| ())?;
        String::try_from(CustomScheme(parsed.scheme()))?;
        if !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.port().is_some()
            || !parsed
                .host_str()
                .is_some_and(|host| host.eq_ignore_ascii_case("tools"))
            || parsed.query().is_some()
            || parsed.fragment().is_some()
        {
            return Err(());
        }
        let mut segments = parsed
            .path()
            .split('/')
            .filter(|segment| !segment.is_empty());
        if segments.next() != Some("connectors") {
            return Err(());
        }
        let id = segments.next().ok_or(())?;
        if id.is_empty()
            || !id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        {
            return Err(());
        }
        if segments.next() != Some("setup") || segments.next().is_some() {
            return Err(());
        }
        Ok(Self(id.to_string()))
    }
}

#[vmux_api::ui_event]
pub struct McpServersRequest;

#[vmux_api::contract(Copy, Default, Eq)]
pub enum McpServerOperation {
    #[default]
    Connect,
    Disconnect,
}

#[vmux_api::contract(Default, Eq)]
pub struct McpServerPending {
    pub id: String,
    pub operation: McpServerOperation,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct McpServerRequest {
    pub id: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct McpServerSelectionRequest {
    pub id: String,
}

#[vmux_api::ui_event]
pub struct McpServerCancelRequest;

#[vmux_api::ui_event]
pub struct McpLinkOpenRequest {
    pub url: String,
    pub external: bool,
}

#[vmux_api::contract(Default, Eq)]
pub struct McpServerResult {
    pub id: String,
    pub operation: McpServerOperation,
    pub success: bool,
    pub message: String,
}

#[cfg(test)]
mod tests {
    use rkyv::rancor;

    use super::*;

    #[test]
    fn connector_setup_urls_select_one_provider_and_reject_other_routes() {
        for scheme in ["vmux", "app"] {
            for id in ["github", "linear"] {
                let route = super::ConnectorSetupRoute(id.into());
                assert_eq!(
                    super::ConnectorSetupRoute::try_from(
                        String::from(ConnectorSetupUrl(&route, scheme)).as_str(),
                    )
                    .ok(),
                    Some(route)
                );
            }
        }
        for url in [
            "https://tools/connectors/github/setup",
            "vmux://tools/connectors",
            "vmux://tools/connectors/github",
            "vmux://tools/connectors/github/setup/other",
            "vmux://tools/connectors/github/setup?other=1",
            "vmux://tools/connectors/github%2Flinear/setup",
        ] {
            assert_eq!(super::ConnectorSetupRoute::try_from(url).ok(), None);
        }
    }

    #[test]
    fn server_result_round_trips_inside_state() {
        let state = McpServersUiState {
            selected: Vec::new(),
            authorization: None,
            loaded: true,
            loading: false,
            servers: Vec::new(),
            pending: None,
            result: Some(McpServerResult {
                id: "linear".to_string(),
                operation: McpServerOperation::Connect,
                success: false,
                message: "denied".to_string(),
            }),
        };
        let bytes = rkyv::to_bytes::<rancor::Error>(&state).unwrap();
        let decoded = rkyv::from_bytes::<McpServersUiState, rancor::Error>(&bytes).unwrap();

        assert!(matches!(
            decoded.result,
            Some(McpServerResult { id, success: false, .. }) if id == "linear"
        ));
    }
}

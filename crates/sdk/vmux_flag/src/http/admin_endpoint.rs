use std::error::Error;
use std::fmt;

use bevy_ecs::prelude::*;
use url::Url;
use vmux_api::control::ControlToken;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AdminEndpointError {
    InvalidUrl(String),
    InvalidEndpoint,
    UnsupportedSchema(u32),
    NotLoopback,
}

impl fmt::Display for AdminEndpointError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUrl(detail) => formatter.write_str(detail),
            Self::InvalidEndpoint => formatter.write_str("Invalid feature administration endpoint"),
            Self::UnsupportedSchema(_) => formatter.write_str("unsupported administration schema"),
            Self::NotLoopback => {
                formatter.write_str("feature administration endpoint must be loopback")
            }
        }
    }
}

impl Error for AdminEndpointError {}

#[derive(Component, Clone)]
#[component(immutable)]
pub struct AdminEndpoint {
    pub url: Url,
    pub environment: String,
    pub credential: Option<String>,
    pub source: Option<(Entity, u64)>,
    pub captured: Option<ControlToken>,
    pub schema: u32,
}

pub struct AdminEndpointSpec<'a> {
    pub url: &'a str,
    pub environment: &'a str,
    pub credential: Option<String>,
}

impl TryFrom<AdminEndpointSpec<'_>> for AdminEndpoint {
    type Error = AdminEndpointError;

    fn try_from(spec: AdminEndpointSpec<'_>) -> Result<Self, Self::Error> {
        let url = Url::parse(spec.url)
            .map_err(|error| AdminEndpointError::InvalidUrl(error.to_string()))?;
        let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        if (url.scheme() != "https" && !(local && url.scheme() == "http"))
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || url.path() != "/"
            || spec.environment.is_empty()
            || spec.environment.len() > 64
            || !spec
                .environment
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            || spec.credential.as_ref().is_some_and(|token| {
                token.is_empty()
                    || token.len() > 256
                    || !token.bytes().all(|byte| byte.is_ascii_graphic())
            })
        {
            return Err(AdminEndpointError::InvalidEndpoint);
        }
        Ok(Self {
            schema: if local { 1 } else { 2 },
            source: None,
            captured: None,
            url,
            environment: spec.environment.into(),
            credential: spec.credential,
        })
    }
}

pub struct LoopbackAdminEndpoint(pub AdminEndpoint);

impl TryFrom<AdminEndpoint> for LoopbackAdminEndpoint {
    type Error = AdminEndpointError;

    fn try_from(endpoint: AdminEndpoint) -> Result<Self, Self::Error> {
        if matches!(
            endpoint.url.host_str(),
            Some("localhost" | "127.0.0.1" | "[::1]")
        ) {
            Ok(Self(endpoint))
        } else {
            Err(AdminEndpointError::NotLoopback)
        }
    }
}

pub struct AdminEndpointSchema(pub AdminEndpoint, pub u32);

impl TryFrom<AdminEndpointSchema> for AdminEndpoint {
    type Error = AdminEndpointError;

    fn try_from(
        AdminEndpointSchema(mut endpoint, schema): AdminEndpointSchema,
    ) -> Result<Self, Self::Error> {
        if !matches!(schema, 1 | 2) {
            return Err(AdminEndpointError::UnsupportedSchema(schema));
        }
        endpoint.schema = schema;
        Ok(endpoint)
    }
}

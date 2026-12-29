use std::error::Error;
use std::fmt;

use http::StatusCode;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HttpClientError {
    InvalidRootCertificate(String),
    TlsConfig(String),
    InvalidTlsServerName(String),
    HttpsRequired,
    InvalidUrl(String),
    MissingHost,
    UnsupportedScheme(String),
    InvalidHeaderName(String),
    InvalidHeaderValue {
        name: String,
    },
    InvalidBearerAuth,
    NonAsciiHeaderValue {
        name: String,
    },
    JsonSerialize(String),
    RequestBuild(String),
    InvalidRedirectLocation(String),
    TooManyRedirects {
        limit: usize,
    },
    RedirectRejected(String),
    DnsResolutionFailed {
        host: String,
        port: u16,
        detail: String,
    },
    NoAddressesResolved {
        host: String,
        port: u16,
    },
    ConnectTimedOut,
    ConnectFailed {
        host: String,
        port: u16,
        detail: String,
    },
    TlsHandshake(String),
    Io(String),
    InvalidResponse(String),
    HttpStatus {
        status: StatusCode,
        url: String,
    },
    BodyTooLarge {
        subject: String,
        max_bytes: usize,
    },
}

impl fmt::Display for HttpClientError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRootCertificate(detail) => {
                write!(formatter, "invalid root certificate: {detail}")
            }
            Self::TlsConfig(detail) | Self::TlsHandshake(detail) => formatter.write_str(detail),
            Self::InvalidTlsServerName(host) => {
                if host.is_empty() {
                    formatter.write_str("invalid TLS server name")
                } else {
                    write!(formatter, "invalid TLS server name '{host}'")
                }
            }
            Self::HttpsRequired => formatter.write_str("HTTP client requires HTTPS URL"),
            Self::InvalidUrl(detail)
            | Self::JsonSerialize(detail)
            | Self::RequestBuild(detail)
            | Self::RedirectRejected(detail)
            | Self::Io(detail)
            | Self::InvalidResponse(detail) => formatter.write_str(detail),
            Self::MissingHost => formatter.write_str("HTTP request URL missing host"),
            Self::UnsupportedScheme(scheme) => {
                if scheme.is_empty() {
                    formatter.write_str("HTTP request URL unsupported scheme")
                } else {
                    write!(formatter, "unsupported URL scheme '{scheme}'")
                }
            }
            Self::InvalidHeaderName(name) => {
                write!(formatter, "invalid HTTP header name '{name}'")
            }
            Self::InvalidHeaderValue { name } => {
                write!(formatter, "invalid HTTP header value for '{name}'")
            }
            Self::InvalidBearerAuth => formatter.write_str("invalid bearer authorization header"),
            Self::NonAsciiHeaderValue { name } => {
                write!(formatter, "non-ASCII HTTP header value for {name}")
            }
            Self::InvalidRedirectLocation(detail) => {
                write!(formatter, "invalid redirect location: {detail}")
            }
            Self::TooManyRedirects { .. } => formatter.write_str("too many redirects"),
            Self::DnsResolutionFailed { host, port, detail } => {
                write!(
                    formatter,
                    "DNS resolution failed for {host}:{port}: {detail}"
                )
            }
            Self::NoAddressesResolved { host, port } => {
                write!(formatter, "no addresses resolved for {host}:{port}")
            }
            Self::ConnectTimedOut => formatter.write_str("HTTP connect timed out"),
            Self::ConnectFailed { host, port, detail } => {
                write!(formatter, "failed to connect to {host}:{port}: {detail}")
            }
            Self::HttpStatus { status, url } => write!(formatter, "HTTP {status} for {url}"),
            Self::BodyTooLarge { subject, max_bytes } => {
                write!(formatter, "{subject} exceeds {max_bytes} bytes")
            }
        }
    }
}

impl Error for HttpClientError {}

use std::error::Error;
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuicEndpointError {
    CertificateGeneration(String),
    MissingCertificate,
    CertificateParse(String),
    MissingPrivateKey,
    PrivateKeyParse(String),
    TlsConfig(String),
    QuicServerConfig(String),
    QuicClientConfig(String),
    ServerBind(String),
    ClientBind(String),
    ServerTunnelBind(String),
    ClientTunnelBind(String),
    ProbeConnect(String),
    ProbeHandshake(String),
    ResolveFailed(String, String),
    ResolvedEmpty(String),
}

impl fmt::Display for QuicEndpointError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CertificateGeneration(detail) => {
                write!(formatter, "certificate generation failed: {detail}")
            }
            Self::MissingCertificate => formatter.write_str("certificate file held no certificate"),
            Self::CertificateParse(detail) => {
                write!(formatter, "certificate parse failed: {detail}")
            }
            Self::MissingPrivateKey => formatter.write_str("private key file held no key"),
            Self::PrivateKeyParse(detail) => {
                write!(formatter, "private key parse failed: {detail}")
            }
            Self::TlsConfig(detail) => write!(formatter, "TLS config failed: {detail}"),
            Self::QuicServerConfig(detail) => {
                write!(formatter, "QUIC server config failed: {detail}")
            }
            Self::QuicClientConfig(detail) => {
                write!(formatter, "QUIC client config failed: {detail}")
            }
            Self::ServerBind(detail) => write!(formatter, "QUIC bind failed: {detail}"),
            Self::ClientBind(detail) => write!(formatter, "QUIC client bind failed: {detail}"),
            Self::ServerTunnelBind(detail) => {
                write!(formatter, "tunnel endpoint failed: {detail}")
            }
            Self::ClientTunnelBind(detail) => {
                write!(formatter, "QUIC tunnel endpoint failed: {detail}")
            }
            Self::ProbeConnect(detail) => write!(formatter, "probe connect failed: {detail}"),
            Self::ProbeHandshake(detail) => write!(formatter, "probe handshake failed: {detail}"),
            Self::ResolveFailed(host, detail) => write!(formatter, "resolve {host}: {detail}"),
            Self::ResolvedEmpty(host) => write!(formatter, "{host} resolved to nothing"),
        }
    }
}

impl Error for QuicEndpointError {}

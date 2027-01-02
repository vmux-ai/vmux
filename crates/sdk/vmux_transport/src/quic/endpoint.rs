use std::fmt::Write;
use std::future::{Future, IntoFuture};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use quinn::crypto::rustls::{QuicClientConfig, QuicServerConfig as RustlsQuicServerConfig};
use quinn::{
    AsyncUdpSocket, ClientConfig, Endpoint, EndpointConfig, ServerConfig, TokioRuntime,
    TransportConfig,
};
use ring::digest;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::ring::default_provider;
use rustls::crypto::verify_tls13_signature;
use rustls::pki_types::pem::{Error as PemError, PemObject};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::version::TLS13;
use rustls::{DigitallySignedStruct, SignatureScheme};
use tokio::net::lookup_host;
use vmux_path::EnvText;

pub use super::QuicEndpointError;
use super::{ALPN, PROBE_ALPN};

pub const MAX_IDLE_TIMEOUT_MS: u32 = 30_000;

pub const KEEP_ALIVE_MS: u64 = 10_000;

pub const RECEIVE_WINDOW: u32 = 8 * 1024 * 1024;

pub const MAX_CONCURRENT_BIDI_STREAMS: u32 = 64;

pub const MAX_CONCURRENT_UNI_STREAMS: u32 = 0;

#[derive(Clone, Debug)]
pub struct SelfSignedIdentity {
    pub certificate_pem: String,
    pub private_key_pem: String,
    pub fingerprint: String,
}

impl TryFrom<Vec<String>> for SelfSignedIdentity {
    type Error = QuicEndpointError;

    fn try_from(subject_alt_names: Vec<String>) -> Result<Self, Self::Error> {
        let certified = rcgen::generate_simple_self_signed(subject_alt_names)
            .map_err(|error| QuicEndpointError::CertificateGeneration(error.to_string()))?;
        let digest = digest::digest(&digest::SHA256, certified.cert.der().as_ref());
        let mut fingerprint = String::with_capacity(digest.as_ref().len() * 2);
        for byte in digest.as_ref() {
            let _ = write!(fingerprint, "{byte:02x}");
        }
        Ok(Self {
            certificate_pem: certified.cert.pem(),
            private_key_pem: certified.signing_key.serialize_pem(),
            fingerprint,
        })
    }
}

impl TryFrom<(String, String)> for SelfSignedIdentity {
    type Error = QuicEndpointError;

    fn try_from((certificate_pem, private_key_pem): (String, String)) -> Result<Self, Self::Error> {
        let certificate = CertificateDer::pem_slice_iter(certificate_pem.as_bytes())
            .next()
            .ok_or(QuicEndpointError::MissingCertificate)?
            .map_err(|error| QuicEndpointError::CertificateParse(error.to_string()))?;
        let digest = digest::digest(&digest::SHA256, certificate.as_ref());
        let mut fingerprint = String::with_capacity(digest.as_ref().len() * 2);
        for byte in digest.as_ref() {
            let _ = write!(fingerprint, "{byte:02x}");
        }
        Ok(Self {
            certificate_pem,
            private_key_pem,
            fingerprint,
        })
    }
}

pub struct QuicServerConfig(pub ServerConfig);

impl TryFrom<&SelfSignedIdentity> for QuicServerConfig {
    type Error = QuicEndpointError;

    fn try_from(identity: &SelfSignedIdentity) -> Result<Self, Self::Error> {
        let address = (Ipv4Addr::UNSPECIFIED, 0).into();
        ServerBind::try_from((identity, vec![ALPN.to_vec()], address)).map(|bind| Self(bind.config))
    }
}

pub struct QuicServerEndpoint(pub Endpoint);

impl TryFrom<(&SelfSignedIdentity, SocketAddr)> for QuicServerEndpoint {
    type Error = QuicEndpointError;

    fn try_from(
        (identity, address): (&SelfSignedIdentity, SocketAddr),
    ) -> Result<Self, Self::Error> {
        let config = QuicServerConfig::try_from(identity)?.0;
        BoundEndpoint::try_from(ServerBind { config, address }).map(|bound| Self(bound.0))
    }
}

impl TryFrom<(&SelfSignedIdentity, SocketAddr, bool)> for QuicServerEndpoint {
    type Error = QuicEndpointError;

    fn try_from(
        (identity, address, answer_probes): (&SelfSignedIdentity, SocketAddr, bool),
    ) -> Result<Self, Self::Error> {
        let alpn = if answer_probes {
            vec![ALPN.to_vec(), PROBE_ALPN.to_vec()]
        } else {
            vec![ALPN.to_vec()]
        };
        let bind = ServerBind::try_from((identity, alpn, address))?;
        BoundEndpoint::try_from(bind).map(|bound| Self(bound.0))
    }
}

impl TryFrom<(Arc<dyn AsyncUdpSocket>, &SelfSignedIdentity)> for QuicServerEndpoint {
    type Error = QuicEndpointError;

    fn try_from(
        (socket, identity): (Arc<dyn AsyncUdpSocket>, &SelfSignedIdentity),
    ) -> Result<Self, Self::Error> {
        let config = QuicServerConfig::try_from(identity)?.0;
        BoundEndpoint::try_from(AbstractBind {
            server_config: Some(config),
            socket,
            is_server: true,
        })
        .map(|bound| Self(bound.0))
    }
}

#[derive(Clone, Debug)]
pub enum Trust {
    Desktop { fingerprint: String },
    Relay,
}

pub struct QuicClientEndpoint(pub Endpoint);

impl TryFrom<(&Trust, SocketAddr)> for QuicClientEndpoint {
    type Error = QuicEndpointError;

    fn try_from((trust, remote): (&Trust, SocketAddr)) -> Result<Self, Self::Error> {
        let local: SocketAddr = if remote.is_ipv4() {
            (Ipv4Addr::UNSPECIFIED, 0).into()
        } else {
            (Ipv6Addr::UNSPECIFIED, 0).into()
        };
        let mut effective = trust.clone();
        if matches!(trust, Trust::Relay)
            && remote.ip().is_loopback()
            && matches!(option_env!("VMUX_BUILD_PROFILE"), Some("dev" | "local"))
            && let Some(fingerprint) = EnvText::from("VMUX_LOCAL_QUIC_FINGERPRINT").0
        {
            effective = Trust::Desktop { fingerprint };
        }
        BoundEndpoint::try_from(ClientBind::try_from((local, &effective, ALPN))?)
            .map(|bound| Self(bound.0))
    }
}

impl TryFrom<(&Trust, Arc<dyn AsyncUdpSocket>)> for QuicClientEndpoint {
    type Error = QuicEndpointError;

    fn try_from((trust, socket): (&Trust, Arc<dyn AsyncUdpSocket>)) -> Result<Self, Self::Error> {
        let mut endpoint = BoundEndpoint::try_from(AbstractBind {
            server_config: None,
            socket,
            is_server: false,
        })?
        .0;
        let config = ClientBind::try_from(((Ipv4Addr::UNSPECIFIED, 0).into(), trust, ALPN))?.config;
        endpoint.set_default_client_config(config);
        Ok(Self(endpoint))
    }
}

pub struct QuicProbe<'a> {
    pub trust: &'a Trust,
    pub remote: SocketAddr,
    pub server_name: &'a str,
}

impl<'a> IntoFuture for QuicProbe<'a> {
    type Output = Result<(), QuicEndpointError>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let local: SocketAddr = if self.remote.is_ipv4() {
                (Ipv4Addr::UNSPECIFIED, 0).into()
            } else {
                (Ipv6Addr::UNSPECIFIED, 0).into()
            };
            let endpoint =
                BoundEndpoint::try_from(ClientBind::try_from((local, self.trust, PROBE_ALPN))?)?.0;
            let connection = endpoint
                .connect(self.remote, self.server_name)
                .map_err(|error| QuicEndpointError::ProbeConnect(error.to_string()))?
                .await
                .map_err(|error| QuicEndpointError::ProbeHandshake(error.to_string()))?;
            connection.close(0u32.into(), b"probe");
            endpoint.wait_idle().await;
            Ok(())
        })
    }
}

struct BoundEndpoint(Endpoint);

struct ServerBind {
    config: ServerConfig,
    address: SocketAddr,
}

impl TryFrom<(&SelfSignedIdentity, Vec<Vec<u8>>, SocketAddr)> for ServerBind {
    type Error = QuicEndpointError;

    fn try_from(
        (identity, alpn_protocols, address): (&SelfSignedIdentity, Vec<Vec<u8>>, SocketAddr),
    ) -> Result<Self, Self::Error> {
        let certificates: Vec<CertificateDer<'static>> =
            CertificateDer::pem_slice_iter(identity.certificate_pem.as_bytes())
                .collect::<Result<_, _>>()
                .map_err(|error| QuicEndpointError::CertificateParse(error.to_string()))?;
        let key: PrivateKeyDer<'static> =
            match PrivateKeyDer::from_pem_slice(identity.private_key_pem.as_bytes()) {
                Ok(key) => key,
                Err(PemError::NoItemsFound) => {
                    return Err(QuicEndpointError::MissingPrivateKey);
                }
                Err(error) => return Err(QuicEndpointError::PrivateKeyParse(error.to_string())),
            };
        let mut crypto = rustls::ServerConfig::builder_with_provider(Arc::new(default_provider()))
            .with_protocol_versions(&[&TLS13])
            .map_err(|error| QuicEndpointError::TlsConfig(error.to_string()))?
            .with_no_client_auth()
            .with_single_cert(certificates, key)
            .map_err(|error| QuicEndpointError::TlsConfig(error.to_string()))?;
        crypto.alpn_protocols = alpn_protocols;
        let quic = RustlsQuicServerConfig::try_from(crypto)
            .map_err(|error| QuicEndpointError::QuicServerConfig(error.to_string()))?;
        let mut transport = TransportConfig::default();
        transport.max_idle_timeout(Some(
            Duration::from_millis(MAX_IDLE_TIMEOUT_MS as u64)
                .try_into()
                .expect("idle timeout fits"),
        ));
        transport.keep_alive_interval(Some(Duration::from_millis(KEEP_ALIVE_MS)));
        transport.receive_window(RECEIVE_WINDOW.into());
        transport.max_concurrent_bidi_streams(MAX_CONCURRENT_BIDI_STREAMS.into());
        transport.max_concurrent_uni_streams(MAX_CONCURRENT_UNI_STREAMS.into());
        let mut config = ServerConfig::with_crypto(Arc::new(quic));
        config.transport_config(Arc::new(transport));
        Ok(Self { config, address })
    }
}

struct ClientBind {
    address: SocketAddr,
    config: ClientConfig,
}

impl TryFrom<(SocketAddr, &Trust, &[u8])> for ClientBind {
    type Error = QuicEndpointError;

    fn try_from((address, trust, alpn): (SocketAddr, &Trust, &[u8])) -> Result<Self, Self::Error> {
        let builder = rustls::ClientConfig::builder_with_provider(Arc::new(default_provider()))
            .with_protocol_versions(&[&TLS13])
            .map_err(|error| QuicEndpointError::TlsConfig(error.to_string()))?;
        let mut crypto = match trust {
            Trust::Desktop { fingerprint } => builder
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(PinnedCertificate {
                    expected: fingerprint.to_ascii_lowercase(),
                }))
                .with_no_client_auth(),
            Trust::Relay => {
                let roots = rustls::RootCertStore {
                    roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
                };
                builder.with_root_certificates(roots).with_no_client_auth()
            }
        };
        crypto.alpn_protocols = vec![alpn.to_vec()];
        let quic = QuicClientConfig::try_from(crypto)
            .map_err(|error| QuicEndpointError::QuicClientConfig(error.to_string()))?;
        let mut transport = TransportConfig::default();
        transport.max_idle_timeout(Some(
            Duration::from_millis(MAX_IDLE_TIMEOUT_MS as u64)
                .try_into()
                .expect("idle timeout fits"),
        ));
        transport.keep_alive_interval(Some(Duration::from_millis(KEEP_ALIVE_MS)));
        transport.receive_window(RECEIVE_WINDOW.into());
        transport.max_concurrent_bidi_streams(MAX_CONCURRENT_BIDI_STREAMS.into());
        transport.max_concurrent_uni_streams(MAX_CONCURRENT_UNI_STREAMS.into());
        let mut config = ClientConfig::new(Arc::new(quic));
        config.transport_config(Arc::new(transport));
        Ok(Self { address, config })
    }
}

struct AbstractBind {
    server_config: Option<ServerConfig>,
    socket: Arc<dyn AsyncUdpSocket>,
    is_server: bool,
}

impl TryFrom<ServerBind> for BoundEndpoint {
    type Error = QuicEndpointError;

    fn try_from(bind: ServerBind) -> Result<Self, Self::Error> {
        Endpoint::server(bind.config, bind.address)
            .map(Self)
            .map_err(|error| QuicEndpointError::ServerBind(error.to_string()))
    }
}

impl TryFrom<ClientBind> for BoundEndpoint {
    type Error = QuicEndpointError;

    fn try_from(bind: ClientBind) -> Result<Self, Self::Error> {
        let mut endpoint = Endpoint::client(bind.address)
            .map_err(|error| QuicEndpointError::ClientBind(error.to_string()))?;
        endpoint.set_default_client_config(bind.config);
        Ok(Self(endpoint))
    }
}

impl TryFrom<AbstractBind> for BoundEndpoint {
    type Error = QuicEndpointError;

    fn try_from(bind: AbstractBind) -> Result<Self, Self::Error> {
        Endpoint::new_with_abstract_socket(
            EndpointConfig::default(),
            bind.server_config,
            bind.socket,
            Arc::new(TokioRuntime),
        )
        .map(Self)
        .map_err(|error| {
            if bind.is_server {
                QuicEndpointError::ServerTunnelBind(error.to_string())
            } else {
                QuicEndpointError::ClientTunnelBind(error.to_string())
            }
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuicAddress<'a> {
    pub host: &'a str,
    pub port: u16,
}

impl<'a> IntoFuture for QuicAddress<'a> {
    type Output = Result<SocketAddr, QuicEndpointError>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let all: Vec<SocketAddr> = lookup_host((self.host, self.port))
                .await
                .map_err(|e| QuicEndpointError::ResolveFailed(self.host.into(), e.to_string()))?
                .collect();
            let first = all.iter().find(|a| a.is_ipv4()).or(all.first()).copied();
            first.ok_or_else(|| QuicEndpointError::ResolvedEmpty(self.host.into()))
        })
    }
}

#[derive(Debug)]
struct PinnedCertificate {
    expected: String,
}

impl PartialEq<str> for PinnedCertificate {
    fn eq(&self, presented: &str) -> bool {
        let (left, right) = (presented.as_bytes(), self.expected.as_bytes());
        if left.len() != right.len() {
            return false;
        }
        let mut difference = 0u8;
        for index in 0..left.len() {
            difference |= left[index] ^ right[index];
        }
        difference == 0
    }
}

impl ServerCertVerifier for PinnedCertificate {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let digest = digest::digest(&digest::SHA256, end_entity.as_ref());
        let mut fingerprint = String::with_capacity(digest.as_ref().len() * 2);
        for byte in digest.as_ref() {
            let _ = write!(fingerprint, "{byte:02x}");
        }
        if *self == *fingerprint {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::General(
                "certificate fingerprint does not match the paired desktop".to_string(),
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("TLS 1.2 is not offered".to_string()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &default_provider().signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fingerprint_is_stable_and_key_specific() {
        let first = SelfSignedIdentity::try_from(vec!["localhost".into()]).unwrap();
        let second = SelfSignedIdentity::try_from(vec!["localhost".into()]).unwrap();

        assert_eq!(first.fingerprint.len(), 64);
        assert!(
            first
                .fingerprint
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );
        assert_ne!(
            first.fingerprint, second.fingerprint,
            "two independently generated identities must not share a fingerprint"
        );
    }

    #[test]
    fn an_identity_reloaded_from_pem_keeps_its_fingerprint() {
        let minted = SelfSignedIdentity::try_from(vec!["localhost".into()]).unwrap();

        let reloaded = SelfSignedIdentity::try_from((
            minted.certificate_pem.clone(),
            minted.private_key_pem.clone(),
        ))
        .unwrap();

        assert_eq!(reloaded.fingerprint, minted.fingerprint);
    }

    #[tokio::test]
    async fn configs_build_for_both_ends() {
        let identity =
            SelfSignedIdentity::try_from(vec!["localhost".into(), "127.0.0.1".into()]).unwrap();
        let remote: SocketAddr = (Ipv4Addr::LOCALHOST, 443).into();

        QuicServerConfig::try_from(&identity).unwrap();
        QuicClientEndpoint::try_from((
            &Trust::Desktop {
                fingerprint: identity.fingerprint.clone(),
            },
            remote,
        ))
        .unwrap();
        QuicClientEndpoint::try_from((&Trust::Relay, remote)).unwrap();
    }

    #[test]
    fn comparison_rejects_a_different_or_truncated_fingerprint() {
        let pin = PinnedCertificate {
            expected: "abcd".into(),
        };

        assert!(pin == *"abcd");
        assert!(pin != *"abce");
        assert!(pin != *"abc");
    }
}

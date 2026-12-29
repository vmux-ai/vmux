use std::env;
use std::fmt::Write;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use quinn::crypto::rustls::{QuicClientConfig, QuicServerConfig};
use quinn::{
    AsyncUdpSocket, ClientConfig, Endpoint, EndpointConfig, ServerConfig, TokioRuntime,
    TransportConfig,
};
use ring::digest;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::ring::default_provider;
use rustls::crypto::{CryptoProvider, verify_tls13_signature};
use rustls::pki_types::pem::{Error as PemError, PemObject};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::version::TLS13;
use rustls::{DigitallySignedStruct, SignatureScheme};
use tokio::net::lookup_host;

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

impl SelfSignedIdentity {
    pub fn generate(subject_alt_names: Vec<String>) -> Result<Self, QuicEndpointError> {
        let certified = rcgen::generate_simple_self_signed(subject_alt_names)
            .map_err(|error| QuicEndpointError::CertificateGeneration(error.to_string()))?;
        Ok(Self {
            certificate_pem: certified.cert.pem(),
            private_key_pem: certified.signing_key.serialize_pem(),
            fingerprint: Self::fingerprint_of(certified.cert.der()),
        })
    }

    pub fn from_pem(
        certificate_pem: String,
        private_key_pem: String,
    ) -> Result<Self, QuicEndpointError> {
        let fingerprint = Self::fingerprint_of_pem(&certificate_pem)?;
        Ok(Self {
            certificate_pem,
            private_key_pem,
            fingerprint,
        })
    }

    pub fn fingerprint_of_pem(certificate_pem: &str) -> Result<String, QuicEndpointError> {
        let certificate = CertificateDer::pem_slice_iter(certificate_pem.as_bytes())
            .next()
            .ok_or(QuicEndpointError::MissingCertificate)?
            .map_err(|error| QuicEndpointError::CertificateParse(error.to_string()))?;
        Ok(Self::fingerprint_of(&certificate))
    }

    pub fn fingerprint_of(certificate: &CertificateDer<'_>) -> String {
        let digest = digest::digest(&digest::SHA256, certificate.as_ref());
        let mut hex = String::with_capacity(digest.as_ref().len() * 2);
        for byte in digest.as_ref() {
            let _ = write!(hex, "{byte:02x}");
        }
        hex
    }

    pub fn listen(&self, address: SocketAddr) -> Result<Endpoint, QuicEndpointError> {
        let config = self.server_config()?;
        BoundEndpoint::try_from(ServerBind { config, address }).map(|bound| bound.0)
    }

    pub fn listen_answering_probes(
        &self,
        address: SocketAddr,
    ) -> Result<Endpoint, QuicEndpointError> {
        let config = self.server_config_offering(vec![ALPN.to_vec(), PROBE_ALPN.to_vec()])?;
        BoundEndpoint::try_from(ServerBind { config, address }).map(|bound| bound.0)
    }

    pub fn server_endpoint_on(
        &self,
        socket: Arc<dyn AsyncUdpSocket>,
    ) -> Result<Endpoint, QuicEndpointError> {
        let config = self.server_config()?;
        BoundEndpoint::try_from(AbstractBind {
            server_config: Some(config),
            socket,
            is_server: true,
        })
        .map(|bound| bound.0)
    }

    pub fn server_config(&self) -> Result<ServerConfig, QuicEndpointError> {
        self.server_config_offering(vec![ALPN.to_vec()])
    }

    fn server_config_offering(
        &self,
        alpn_protocols: Vec<Vec<u8>>,
    ) -> Result<ServerConfig, QuicEndpointError> {
        let certificates: Vec<CertificateDer<'static>> =
            CertificateDer::pem_slice_iter(self.certificate_pem.as_bytes())
                .collect::<Result<_, _>>()
                .map_err(|error| QuicEndpointError::CertificateParse(error.to_string()))?;
        let key: PrivateKeyDer<'static> =
            match PrivateKeyDer::from_pem_slice(self.private_key_pem.as_bytes()) {
                Ok(key) => key,
                Err(PemError::NoItemsFound) => {
                    return Err(QuicEndpointError::MissingPrivateKey);
                }
                Err(error) => return Err(QuicEndpointError::PrivateKeyParse(error.to_string())),
            };

        let mut crypto = rustls::ServerConfig::builder_with_provider(Trust::crypto_provider())
            .with_protocol_versions(&[&TLS13])
            .map_err(|error| QuicEndpointError::TlsConfig(error.to_string()))?
            .with_no_client_auth()
            .with_single_cert(certificates, key)
            .map_err(|error| QuicEndpointError::TlsConfig(error.to_string()))?;
        crypto.alpn_protocols = alpn_protocols;

        let quic = QuicServerConfig::try_from(crypto)
            .map_err(|error| QuicEndpointError::QuicServerConfig(error.to_string()))?;
        let mut config = ServerConfig::with_crypto(Arc::new(quic));
        config.transport_config(Trust::transport_config());
        Ok(config)
    }
}

#[derive(Clone, Debug)]
pub enum Trust {
    Desktop { fingerprint: String },
    Relay,
}

impl Trust {
    pub fn endpoint(&self, remote: SocketAddr) -> Result<Endpoint, QuicEndpointError> {
        let local: SocketAddr = if remote.is_ipv4() {
            (Ipv4Addr::UNSPECIFIED, 0).into()
        } else {
            (Ipv6Addr::UNSPECIFIED, 0).into()
        };
        let mut endpoint = BoundEndpoint::try_from(ClientBind(local))?.0;
        let mut trust = self.clone();
        if matches!(self, Self::Relay)
            && remote.ip().is_loopback()
            && matches!(option_env!("VMUX_BUILD_PROFILE"), Some("dev" | "local"))
            && let Ok(fingerprint) = env::var("VMUX_LOCAL_QUIC_FINGERPRINT")
        {
            trust = Self::Desktop { fingerprint };
        }
        endpoint.set_default_client_config(trust.client_config()?);
        Ok(endpoint)
    }

    pub fn endpoint_on(
        &self,
        socket: Arc<dyn AsyncUdpSocket>,
    ) -> Result<Endpoint, QuicEndpointError> {
        let mut endpoint = BoundEndpoint::try_from(AbstractBind {
            server_config: None,
            socket,
            is_server: false,
        })?
        .0;
        endpoint.set_default_client_config(self.client_config()?);
        Ok(endpoint)
    }

    pub async fn probe(
        &self,
        remote: SocketAddr,
        server_name: &str,
    ) -> Result<(), QuicEndpointError> {
        let local: SocketAddr = if remote.is_ipv4() {
            (Ipv4Addr::UNSPECIFIED, 0).into()
        } else {
            (Ipv6Addr::UNSPECIFIED, 0).into()
        };
        let mut endpoint = BoundEndpoint::try_from(ClientBind(local))?.0;
        endpoint.set_default_client_config(self.client_config_offering(PROBE_ALPN)?);

        let connection = endpoint
            .connect(remote, server_name)
            .map_err(|error| QuicEndpointError::ProbeConnect(error.to_string()))?
            .await
            .map_err(|error| QuicEndpointError::ProbeHandshake(error.to_string()))?;
        connection.close(0u32.into(), b"probe");
        endpoint.wait_idle().await;
        Ok(())
    }

    fn client_config(&self) -> Result<ClientConfig, QuicEndpointError> {
        self.client_config_offering(ALPN)
    }

    fn client_config_offering(&self, alpn: &[u8]) -> Result<ClientConfig, QuicEndpointError> {
        let builder = rustls::ClientConfig::builder_with_provider(Self::crypto_provider())
            .with_protocol_versions(&[&TLS13])
            .map_err(|error| QuicEndpointError::TlsConfig(error.to_string()))?;

        let mut crypto = match self {
            Self::Desktop { fingerprint } => builder
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(PinnedCertificate {
                    expected: fingerprint.to_ascii_lowercase(),
                }))
                .with_no_client_auth(),
            Self::Relay => {
                let roots = rustls::RootCertStore {
                    roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
                };
                builder.with_root_certificates(roots).with_no_client_auth()
            }
        };
        crypto.alpn_protocols = vec![alpn.to_vec()];

        let quic = QuicClientConfig::try_from(crypto)
            .map_err(|error| QuicEndpointError::QuicClientConfig(error.to_string()))?;
        let mut config = ClientConfig::new(Arc::new(quic));
        config.transport_config(Self::transport_config());
        Ok(config)
    }

    fn crypto_provider() -> Arc<CryptoProvider> {
        Arc::new(default_provider())
    }

    fn transport_config() -> Arc<TransportConfig> {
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
        Arc::new(transport)
    }
}

struct BoundEndpoint(Endpoint);

struct ServerBind {
    config: ServerConfig,
    address: SocketAddr,
}

struct ClientBind(SocketAddr);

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
        Endpoint::client(bind.0)
            .map(Self)
            .map_err(|error| QuicEndpointError::ClientBind(error.to_string()))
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

impl<'a> QuicAddress<'a> {
    pub const fn new(host: &'a str, port: u16) -> Self {
        Self { host, port }
    }

    pub async fn resolve(&self) -> Result<SocketAddr, QuicEndpointError> {
        let all: Vec<SocketAddr> = lookup_host((self.host, self.port))
            .await
            .map_err(|e| QuicEndpointError::ResolveFailed(self.host.into(), e.to_string()))?
            .collect();
        let first = all.iter().find(|a| a.is_ipv4()).or(all.first()).copied();
        first.ok_or_else(|| QuicEndpointError::ResolvedEmpty(self.host.into()))
    }

    pub async fn resolve_preferring_ipv4(
        host: &'a str,
        port: u16,
    ) -> Result<SocketAddr, QuicEndpointError> {
        Self::new(host, port).resolve().await
    }
}

#[derive(Debug)]
struct PinnedCertificate {
    expected: String,
}

impl PinnedCertificate {
    fn matches(&self, presented: &str) -> bool {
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
        if self.matches(&SelfSignedIdentity::fingerprint_of(end_entity)) {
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
            &Trust::crypto_provider().signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        Trust::crypto_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fingerprint_is_stable_and_key_specific() {
        let first = SelfSignedIdentity::generate(vec!["localhost".into()]).unwrap();
        let second = SelfSignedIdentity::generate(vec!["localhost".into()]).unwrap();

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
        let minted = SelfSignedIdentity::generate(vec!["localhost".into()]).unwrap();

        let reloaded = SelfSignedIdentity::from_pem(
            minted.certificate_pem.clone(),
            minted.private_key_pem.clone(),
        )
        .unwrap();

        assert_eq!(reloaded.fingerprint, minted.fingerprint);
        assert_eq!(
            SelfSignedIdentity::fingerprint_of_pem(&minted.certificate_pem).unwrap(),
            minted.fingerprint
        );
    }

    #[test]
    fn configs_build_for_both_ends() {
        let identity =
            SelfSignedIdentity::generate(vec!["localhost".into(), "127.0.0.1".into()]).unwrap();

        identity.server_config().unwrap();
        Trust::Desktop {
            fingerprint: identity.fingerprint.clone(),
        }
        .client_config()
        .unwrap();
        Trust::Relay.client_config().unwrap();
    }

    #[test]
    fn comparison_rejects_a_different_or_truncated_fingerprint() {
        let pin = PinnedCertificate {
            expected: "abcd".into(),
        };

        assert!(pin.matches("abcd"));
        assert!(!pin.matches("abce"));
        assert!(!pin.matches("abc"));
    }
}

use std::io::{ErrorKind, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use rustls::crypto::ring;
use rustls::pki_types::PrivateKeyDer;
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use url::Url;
use vmux_http::client::{HttpClient, HttpClientConfig, HttpClientRequest};
use zeroize::Zeroizing;

use super::{Authorization, AuthorizedRequest, Get, LoopbackGet};

struct TlsFixture {
    url: String,
    certificate_der: Vec<u8>,
    stopped: Arc<AtomicBool>,
    connections: Arc<AtomicUsize>,
    requests: Arc<Mutex<Vec<String>>>,
    worker: Option<JoinHandle<()>>,
}

impl TlsFixture {
    fn new(redirect: Option<String>) -> Self {
        let key = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
        let certificate_der = key.cert.der().to_vec();
        let config = ServerConfig::builder_with_provider(Arc::new(ring::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![key.cert.der().clone()],
                PrivateKeyDer::Pkcs8(key.signing_key.serialize_der().into()),
            )
            .unwrap();
        let config = Arc::new(config);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("https://{}", listener.local_addr().unwrap());
        let next = match redirect {
            Some(next) => {
                let mut next = Url::parse(&next).unwrap();
                if next.port() == Some(0) {
                    next.set_port(Some(listener.local_addr().unwrap().port()))
                        .unwrap();
                }
                next.to_string()
            }
            None => format!("{url}/next"),
        };
        let stopped = Arc::new(AtomicBool::new(false));
        let stopping = stopped.clone();
        let connections = Arc::new(AtomicUsize::new(0));
        let connected = connections.clone();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let received = requests.clone();
        let worker = thread::spawn(move || {
            while !stopping.load(Ordering::Acquire) {
                let (socket, _) = match listener.accept() {
                    Ok(socket) => socket,
                    Err(error) if error.kind() == ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(1));
                        continue;
                    }
                    Err(error) => panic!("{error}"),
                };
                connected.fetch_add(1, Ordering::AcqRel);
                socket.set_nonblocking(false).unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                socket
                    .set_write_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let connection = ServerConnection::new(config.clone()).unwrap();
                let mut stream = StreamOwned::new(connection, socket);
                let mut bytes = Vec::new();
                let mut buffer = [0; 4096];
                while !bytes.windows(4).any(|bytes| bytes == b"\r\n\r\n") && bytes.len() < 8192 {
                    let count = match stream.read(&mut buffer) {
                        Ok(0) | Err(_) => break,
                        Ok(count) => count,
                    };
                    bytes.extend_from_slice(&buffer[..count]);
                }
                if bytes.is_empty() {
                    continue;
                }
                let request = String::from_utf8(bytes).unwrap();
                let response = if request.starts_with("GET /next ") {
                    "HTTP/1.1 200 OK\r\nContent-Length: 16\r\nConnection: close\r\n\r\nfixture complete".to_string()
                } else {
                    format!(
                        "HTTP/1.1 302 Found\r\nLocation: {next}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    )
                };
                received.lock().unwrap().push(request);
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.flush();
            }
        });
        Self {
            url,
            certificate_der,
            stopped,
            connections,
            requests,
            worker: Some(worker),
        }
    }

    fn request(&self) -> Get {
        Get {
            url: format!("{}/start", self.url),
            limit: 1024,
            authorization: Some(
                Authorization::try_from((
                    Zeroizing::new("fixture-token".into()),
                    Url::parse(&self.url).unwrap(),
                ))
                .unwrap(),
            ),
        }
    }
}

impl Drop for TlsFixture {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        self.worker.take().unwrap().join().unwrap();
    }
}

#[test]
fn credential_redirects_preserve_the_accepted_https_origin() {
    let fixture = TlsFixture::new(None);
    let request = fixture.request();
    let mut config = HttpClientConfig::try_from(&request).unwrap();
    config
        .extra_root_certs_der
        .push(fixture.certificate_der.clone());
    let client = HttpClient::new(config).unwrap();
    let response = client
        .send(HttpClientRequest::try_from(&request).unwrap())
        .unwrap();
    let text = String::from_utf8(response.read_bounded(1024, "fixture").unwrap()).unwrap();
    assert_eq!(text, "fixture complete");
    let requests = fixture.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    for request in &*requests {
        assert!(
            request
                .to_ascii_lowercase()
                .contains("authorization: bearer fixture-token")
        );
    }
}

#[test]
fn credential_redirects_refuse_a_different_origin_before_connecting() {
    let rejected = TcpListener::bind("127.0.0.1:0").unwrap();
    rejected.set_nonblocking(true).unwrap();
    let fixture = TlsFixture::new(Some(format!(
        "https://{}/next",
        rejected.local_addr().unwrap()
    )));
    let request = fixture.request();
    let mut config = HttpClientConfig::try_from(&request).unwrap();
    config
        .extra_root_certs_der
        .push(fixture.certificate_der.clone());
    let client = HttpClient::new(config).unwrap();
    assert!(
        client
            .send(HttpClientRequest::try_from(&request).unwrap())
            .is_err()
    );
    assert_eq!(fixture.requests.lock().unwrap().len(), 1);
    assert_eq!(rejected.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
}

#[test]
fn credential_redirects_refuse_plain_http_before_connecting() {
    let fixture = TlsFixture::new(Some("http://127.0.0.1:0/next".into()));
    let request = fixture.request();
    let mut config = HttpClientConfig::try_from(&request).unwrap();
    config
        .extra_root_certs_der
        .push(fixture.certificate_der.clone());
    let client = HttpClient::new(config).unwrap();
    assert!(
        client
            .send(HttpClientRequest::try_from(&request).unwrap())
            .is_err()
    );
    assert_eq!(fixture.connections.load(Ordering::Acquire), 1);
    assert_eq!(fixture.requests.lock().unwrap().len(), 1);
}

#[test]
fn authorization_is_origin_bound_and_sensitive_at_the_http_boundary() {
    let origin = Url::parse("https://api.github.com").unwrap();
    let authorization =
        Authorization::try_from((Zeroizing::new("test-secret".into()), origin)).unwrap();
    let url = Url::parse("https://API.GITHUB.COM:443/repos/example/releases").unwrap();
    let request = HttpClientRequest::try_from(&Get {
        url: url.to_string(),
        limit: 1024,
        authorization: Some(authorization.clone()),
    })
    .unwrap();
    let header = request.headers.get("authorization").unwrap();
    assert_eq!(header.to_str().unwrap(), "Bearer test-secret");
    assert!(!format!("{:?}", request.headers).contains("test-secret"));
    for rejected in [
        "https://example.com/releases",
        "http://api.github.com/releases",
        "https://api.github.com:8443/releases",
    ] {
        assert!(
            HttpClientRequest::try_from(&Get {
                url: rejected.into(),
                limit: 1024,
                authorization: Some(authorization.clone())
            })
            .is_err()
        );
    }
}

#[test]
fn invalid_credentials_do_not_enter_native_http_requests() {
    let origin = Url::parse("https://api.github.com").unwrap();
    let authorization = Authorization::try_from((
        Zeroizing::new("secret\r\nInjected: yes".into()),
        origin.clone(),
    ))
    .unwrap();
    assert!(
        AuthorizedRequest::try_from((
            &authorization,
            HttpClientRequest::get(origin.clone()),
            &origin
        ))
        .is_err()
    );
    assert!(
        Authorization::try_from((
            Zeroizing::new("secret".into()),
            Url::parse("http://api.github.com").unwrap()
        ))
        .is_err()
    );
    assert!(
        !HttpClientRequest::try_from(&Get {
            url: "https://example.com/archive.zip".into(),
            limit: 1024,
            authorization: None
        })
        .unwrap()
        .headers
        .contains_key("authorization")
    );
}

#[test]
fn loopback_get_rejects_non_loopback_hosts() {
    for url in [
        "http://127.0.0.1.evil.example/api/tags",
        "https://evil.example/?next=http://localhost:11434",
        "http://localhost@evil.example/api/tags",
        "file:///etc/passwd",
    ] {
        assert!(
            Url::try_from(&LoopbackGet {
                url: url.into(),
                limit: 1024,
            })
            .is_err(),
            "expected rejection for {url}"
        );
    }
}

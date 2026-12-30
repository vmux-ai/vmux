use std::collections::BTreeSet;
use std::fmt;
use std::io::{self, ErrorKind};
use std::mem;
use std::path::Path;

use serde::Deserialize;

use crate::http::{Response, UnixHttp};

const TRANSIENT_ERRORS: &[ErrorKind] = &[
    ErrorKind::WouldBlock,
    ErrorKind::Interrupted,
    ErrorKind::TimedOut,
    ErrorKind::ConnectionReset,
    ErrorKind::ConnectionAborted,
    ErrorKind::NotConnected,
    ErrorKind::ConnectionRefused,
    ErrorKind::UnexpectedEof,
    ErrorKind::BrokenPipe,
];

pub(crate) struct PortForwarder {
    docker: UnixHttp,
    network: UnixHttp,
    active: BTreeSet<PublishedPort>,
    pending: BTreeSet<PublishedPort>,
}

impl From<(&Path, &Path)> for PortForwarder {
    fn from((docker, network): (&Path, &Path)) -> Self {
        Self {
            docker: UnixHttp::from(docker),
            network: UnixHttp::from(network),
            active: BTreeSet::new(),
            pending: BTreeSet::new(),
        }
    }
}

impl TryFrom<&mut PortForwarder> for () {
    type Error = io::Error;

    fn try_from(forwarder: &mut PortForwarder) -> io::Result<Self> {
        let body =
            Vec::<u8>::try_from(Response::try_from((&forwarder.docker, "/containers/json"))?)?;
        let published: BTreeSet<PublishedPort> = serde_json::from_slice::<Vec<Container>>(&body)
            .map_err(io::Error::other)?
            .into_iter()
            .flat_map(|container| container.ports)
            .filter_map(|port| PublishedPort::try_from(port).ok())
            .collect();
        let body = Vec::<u8>::try_from(Response::try_from((
            &forwarder.network,
            "/services/forwarder/all",
        ))?)?;
        let observed: BTreeSet<PublishedPort> = serde_json::from_slice::<Vec<Mapping>>(&body)
            .map_err(io::Error::other)?
            .into_iter()
            .filter_map(|mapping| PublishedPort::try_from(mapping).ok())
            .collect();
        forwarder.active.retain(|port| observed.contains(port));
        for port in mem::take(&mut forwarder.pending)
            .into_iter()
            .chain(published.iter().copied())
        {
            if observed.contains(&port) {
                forwarder.active.insert(port);
            }
        }
        let mut errors = Vec::new();
        for port in forwarder
            .active
            .difference(&published)
            .copied()
            .collect::<Vec<_>>()
        {
            let local = port.to_string();
            let request = serde_json::to_vec(
                &serde_json::json!({ "local": local, "protocol": port.protocol }),
            )
            .map_err(io::Error::other)?;
            let result = Response::try_from((
                &forwarder.network,
                "/services/forwarder/unexpose",
                request.as_slice(),
            ))
            .and_then(Vec::<u8>::try_from);
            match result {
                Ok(_) => _ = forwarder.active.remove(&port),
                Err(error) => errors.push((error.kind(), format!("{local}: {error}"))),
            }
        }
        for port in published {
            if forwarder.active.contains(&port) {
                continue;
            }
            let local = port.to_string();
            let request = serde_json::to_vec(&serde_json::json!({
                "local": local,
                "remote": format!("192.168.127.2:{}", port.port),
                "protocol": port.protocol,
            }))
            .map_err(io::Error::other)?;
            forwarder.pending.insert(port);
            let result = Response::try_from((
                &forwarder.network,
                "/services/forwarder/expose",
                request.as_slice(),
            ))
            .and_then(Vec::<u8>::try_from);
            match result {
                Ok(_) => {
                    forwarder.pending.remove(&port);
                    forwarder.active.insert(port);
                }
                Err(error) => errors.push((error.kind(), format!("{local}: {error}"))),
            }
        }
        if !errors.is_empty() {
            let mut kind = errors[0].0;
            let mut messages = Vec::with_capacity(errors.len());
            for (error, message) in errors {
                if !TRANSIENT_ERRORS.contains(&error) {
                    kind = error;
                }
                messages.push(message);
            }
            return Err(io::Error::new(kind, messages.join("\n")));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct PublishedPort {
    port: u16,
    protocol: &'static str,
}

impl TryFrom<Port> for PublishedPort {
    type Error = ();

    fn try_from(port: Port) -> Result<Self, Self::Error> {
        let public = port.public.ok_or(())?;
        let protocol = match port.protocol.as_str() {
            "tcp" => "tcp",
            "udp" => "udp",
            _ => return Err(()),
        };
        if public == 0 || !matches!(port.ip.as_str(), "" | "0.0.0.0" | "::") {
            return Err(());
        }
        Ok(Self {
            port: public,
            protocol,
        })
    }
}

impl TryFrom<Mapping> for PublishedPort {
    type Error = ();

    fn try_from(mapping: Mapping) -> Result<Self, Self::Error> {
        let protocol = match mapping.protocol.as_str() {
            "tcp" => "tcp",
            "udp" => "udp",
            _ => return Err(()),
        };
        let local = mapping.local.strip_prefix("127.0.0.1:").ok_or(())?;
        let port = local.parse::<u16>().map_err(|_| ())?;
        if port == 0 || mapping.remote != format!("192.168.127.2:{port}") {
            return Err(());
        }
        Ok(Self { port, protocol })
    }
}

impl fmt::Display for PublishedPort {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "127.0.0.1:{}", self.port)
    }
}

#[derive(Deserialize)]
struct Mapping {
    local: String,
    remote: String,
    protocol: String,
}

#[derive(Deserialize)]
struct Container {
    #[serde(rename = "Ports", default)]
    ports: Vec<Port>,
}

#[derive(Deserialize)]
struct Port {
    #[serde(rename = "PublicPort")]
    public: Option<u16>,
    #[serde(rename = "Type")]
    protocol: String,
    #[serde(rename = "IP", default)]
    ip: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::unix::net::UnixListener;
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    };
    use std::thread::{self, JoinHandle};
    use std::time::Duration;

    #[derive(Default)]
    struct BackendState {
        published: BTreeSet<u16>,
        active: BTreeSet<u16>,
        conflict: Option<u16>,
        lose_removal: bool,
        lose_addition: bool,
        additions: Vec<u16>,
        removals: Vec<u16>,
    }

    struct Backend {
        directory: vmux_test::TempDir,
        state: Arc<Mutex<BackendState>>,
        alive: Arc<AtomicBool>,
        threads: Vec<JoinHandle<()>>,
    }

    impl Backend {
        fn new() -> Self {
            let directory = vmux_test::TempDir::new("vm").unwrap();
            let state = Arc::new(Mutex::new(BackendState::default()));
            let alive = Arc::new(AtomicBool::new(true));
            let mut threads = Vec::new();
            for name in ["docker", "network"] {
                let listener = UnixListener::bind(directory.path().join(name)).unwrap();
                listener.set_nonblocking(true).unwrap();
                let state = state.clone();
                let alive = alive.clone();
                threads.push(thread::spawn(move || {
                    Self::serve(listener, state, alive, name == "docker")
                }));
            }
            Self {
                directory,
                state,
                alive,
                threads,
            }
        }

        fn forwarder(&self) -> PortForwarder {
            PortForwarder::from((
                self.directory.path().join("docker").as_path(),
                self.directory.path().join("network").as_path(),
            ))
        }

        fn serve(
            listener: UnixListener,
            state: Arc<Mutex<BackendState>>,
            alive: Arc<AtomicBool>,
            docker: bool,
        ) {
            while alive.load(Ordering::Acquire) {
                let (mut stream, _) = match listener.accept() {
                    Ok(stream) => stream,
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(1));
                        continue;
                    }
                    Err(error) => panic!("{error}"),
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut reader = BufReader::new(&mut stream);
                let mut request = String::new();
                reader.read_line(&mut request).unwrap();
                let mut length = 0;
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).unwrap();
                    if header == "\r\n" {
                        break;
                    }
                    if let Some(value) = header.strip_prefix("Content-Length: ") {
                        length = value.trim().parse::<usize>().unwrap();
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let mut state = state.lock().unwrap();
                let mut status = 200;
                let body = if docker {
                    let mut ports = Vec::new();
                    for port in &state.published {
                        ports.push(
                            serde_json::json!({"PublicPort":port,"Type":"tcp","IP":"0.0.0.0"}),
                        );
                    }
                    serde_json::to_vec(&serde_json::json!([{"Ports":ports}])).unwrap()
                } else if request.starts_with("GET /services/forwarder/all ") {
                    let mut mappings = Vec::new();
                    for port in &state.active {
                        mappings.push(serde_json::json!({"local":format!("127.0.0.1:{port}"),"remote":format!("192.168.127.2:{port}"),"protocol":"tcp"}));
                    }
                    serde_json::to_vec(&mappings).unwrap()
                } else {
                    let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
                    let port = body["local"]
                        .as_str()
                        .unwrap()
                        .strip_prefix("127.0.0.1:")
                        .unwrap()
                        .parse::<u16>()
                        .unwrap();
                    if request.starts_with("POST /services/forwarder/unexpose ") {
                        state.removals.push(port);
                        if !state.active.remove(&port) {
                            status = 500;
                        }
                        if state.lose_removal {
                            state.lose_removal = false;
                            continue;
                        }
                    } else {
                        assert!(request.starts_with("POST /services/forwarder/expose "));
                        state.additions.push(port);
                        if state.conflict == Some(port) || !state.active.insert(port) {
                            status = 500;
                        }
                        if state.lose_addition {
                            state.lose_addition = false;
                            continue;
                        }
                    }
                    b"proxy result".to_vec()
                };
                write!(
                    stream,
                    "HTTP/1.0 {status} Result\r\nContent-Length: {}\r\n\r\n",
                    body.len()
                )
                .unwrap();
                stream.write_all(&body).unwrap();
            }
        }
    }

    impl Drop for Backend {
        fn drop(&mut self) {
            self.alive.store(false, Ordering::Release);
            for thread in self.threads.drain(..) {
                thread.join().unwrap();
            }
        }
    }

    #[test]
    fn lost_exposure_acknowledgement_is_retired_after_the_container_disappears() {
        let backend = Backend::new();
        {
            let mut state = backend.state.lock().unwrap();
            state.published.insert(8080);
            state.lose_addition = true;
        }
        let mut forwarder = backend.forwarder();
        assert_eq!(
            <()>::try_from(&mut forwarder).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
        backend.state.lock().unwrap().published.clear();
        <()>::try_from(&mut forwarder).unwrap();
        <()>::try_from(&mut forwarder).unwrap();
        let state = backend.state.lock().unwrap();
        assert!(state.active.is_empty());
        assert_eq!(state.additions, [8080]);
        assert_eq!(state.removals, [8080]);
    }

    #[test]
    fn lost_removal_acknowledgement_does_not_block_new_ports_or_repeat_absent_removals() {
        let backend = Backend::new();
        backend.state.lock().unwrap().published.insert(8080);
        let mut forwarder = backend.forwarder();
        <()>::try_from(&mut forwarder).unwrap();
        {
            let mut state = backend.state.lock().unwrap();
            state.published = BTreeSet::from([9090]);
            state.lose_removal = true;
        }
        assert_eq!(
            <()>::try_from(&mut forwarder).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
        assert!(backend.state.lock().unwrap().active.contains(&9090));
        <()>::try_from(&mut forwarder).unwrap();
        let state = backend.state.lock().unwrap();
        assert_eq!(state.removals, [8080]);
        assert_eq!(state.additions, [8080, 9090]);
    }

    #[test]
    fn one_conflicting_port_does_not_starve_other_container_ports() {
        let backend = Backend::new();
        {
            let mut state = backend.state.lock().unwrap();
            state.published = BTreeSet::from([8080, 9090]);
            state.conflict = Some(8080);
        }
        let mut forwarder = backend.forwarder();
        assert!(<()>::try_from(&mut forwarder).is_err());
        assert!(backend.state.lock().unwrap().active.contains(&9090));
        backend.state.lock().unwrap().conflict = None;
        <()>::try_from(&mut forwarder).unwrap();
        assert_eq!(
            backend.state.lock().unwrap().active,
            BTreeSet::from([8080, 9090])
        );
    }

    #[test]
    fn only_published_ports_are_forwarded_and_dual_stack_entries_are_deduplicated() {
        let body = br#"[{"Ports":[
            {"PrivatePort":80,"PublicPort":8080,"Type":"tcp","IP":"0.0.0.0"},
            {"PrivatePort":80,"PublicPort":8080,"Type":"tcp","IP":"::"},
            {"PrivatePort":53,"PublicPort":5353,"Type":"udp","IP":"0.0.0.0"},
            {"PrivatePort":443,"Type":"tcp"},
            {"PrivatePort":90,"PublicPort":9090,"Type":"sctp"}
        ]}]"#;
        let containers: Vec<Container> = serde_json::from_slice(body).unwrap();
        let actual: BTreeSet<PublishedPort> = containers
            .into_iter()
            .flat_map(|container| container.ports)
            .filter_map(|port| PublishedPort::try_from(port).ok())
            .collect();
        let expected = BTreeSet::from([
            PublishedPort {
                port: 8080,
                protocol: "tcp",
            },
            PublishedPort {
                port: 5353,
                protocol: "udp",
            },
        ]);
        assert_eq!(actual, expected);
    }
}

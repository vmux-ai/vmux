use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::thread;
use std::time::Duration;

use bevy_ecs::prelude::Message;

use serde::{Deserialize, Serialize};

use crate::http::{Response, UnixHttp};
use crate::platform::{UnixHttpRequest, UnixHttpResponse};

#[derive(Clone)]
pub struct Client(pub(crate) UnixHttp);

impl From<&Path> for Client {
    fn from(socket: &Path) -> Self {
        Self(UnixHttp::from(socket))
    }
}

impl TryFrom<&Client> for Vec<Container> {
    type Error = io::Error;

    fn try_from(client: &Client) -> io::Result<Self> {
        let mut retries = 0;
        loop {
            match Response::try_from((&client.0, "/containers/json?all=1")) {
                Ok(response) => {
                    return ContainerList::try_from(Vec::<u8>::try_from(response)?.as_slice())
                        .map(|list| list.0);
                }
                Err(error) => {
                    if retries == 2
                        || !matches!(
                            error.kind(),
                            io::ErrorKind::WouldBlock
                                | io::ErrorKind::TimedOut
                                | io::ErrorKind::Interrupted
                                | io::ErrorKind::ConnectionReset
                                | io::ErrorKind::ConnectionAborted
                                | io::ErrorKind::ConnectionRefused
                                | io::ErrorKind::UnexpectedEof
                        )
                    {
                        return Err(error);
                    }
                    retries += 1;
                    thread::sleep(Duration::from_millis(250));
                }
            }
        }
    }
}

pub struct ContainerStopped;

impl TryFrom<(&Client, &str)> for ContainerStopped {
    type Error = io::Error;

    fn try_from((client, id): (&Client, &str)) -> io::Result<Self> {
        let id = Id::try_from(id)?;
        let http = UnixHttp {
            socket: client.0.socket.clone(),
            timeout: Duration::from_secs(30),
        };
        let path = format!("/containers/{}/stop?t=10", id.0);
        let response = Response::try_from((&http, path.as_str(), [].as_slice()))?;
        if response.status == 304 {
            return Ok(Self);
        }
        Vec::<u8>::try_from(response)?;
        Ok(Self)
    }
}

pub struct ContainerRestarted;

impl TryFrom<(&Client, &str)> for ContainerRestarted {
    type Error = io::Error;

    fn try_from((client, id): (&Client, &str)) -> io::Result<Self> {
        let id = Id::try_from(id)?;
        let http = UnixHttp {
            socket: client.0.socket.clone(),
            timeout: Duration::from_secs(30),
        };
        let path = format!("/containers/{}/restart?t=10", id.0);
        let response = Response::try_from((&http, path.as_str(), [].as_slice()))?;
        Vec::<u8>::try_from(response)?;
        Ok(Self)
    }
}

pub struct ContainerRemoved;

impl TryFrom<(&Client, &str)> for ContainerRemoved {
    type Error = io::Error;

    fn try_from((client, id): (&Client, &str)) -> io::Result<Self> {
        let id = Id::try_from(id)?;
        let path = format!("/containers/{}?force=false&v=false", id.0);
        let bytes = UnixHttpResponse::try_from(UnixHttpRequest {
            socket: &client.0.socket,
            timeout: Duration::from_secs(30),
            method: "DELETE",
            path: &path,
            body: &[],
        })?
        .0;
        Vec::<u8>::try_from(Response::try_from(bytes)?)?;
        Ok(Self)
    }
}

impl TryFrom<(&Client, &[String], &crate::Owner)> for Client {
    type Error = io::Error;

    fn try_from((client, ids, owner): (&Client, &[String], &crate::Owner)) -> io::Result<Self> {
        crate::batch::Runtime::try_from((client.clone(), ids, Some(owner)))?;
        Ok(client.clone())
    }
}

impl TryFrom<(&Client, &str)> for Output {
    type Error = io::Error;

    fn try_from((client, id): (&Client, &str)) -> io::Result<Self> {
        let id = Id::try_from(id)?;
        let inspect_path = format!("/containers/{}/json", id.0);
        let inspection =
            Vec::<u8>::try_from(Response::try_from((&client.0, inspect_path.as_str()))?)?;
        let inspection: Inspection =
            serde_json::from_slice(&inspection).map_err(io::Error::other)?;
        let logs_path = format!(
            "/containers/{}/logs?stdout=1&stderr=1&tail=200&timestamps=1",
            id.0
        );
        let body = Vec::<u8>::try_from(Response::try_from((&client.0, logs_path.as_str()))?)?;
        Self::try_from((body.as_slice(), inspection.config.tty))
    }
}

impl TryFrom<(&Client, &str)> for RunState {
    type Error = io::Error;

    fn try_from((client, id): (&Client, &str)) -> io::Result<Self> {
        let id = Id::try_from(id)?;
        let path = format!("/containers/{}/json", id.0);
        let body = Vec::<u8>::try_from(Response::try_from((&client.0, path.as_str()))?)?;
        let observation: Readiness = serde_json::from_slice(&body).map_err(io::Error::other)?;
        Ok(observation.state)
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Container {
    pub id: String,
    pub name: String,
    pub image: String,
    pub state: String,
    pub status: String,
    pub project: String,
    pub service: String,
    pub dependencies: Vec<Dependency>,
    pub ports: Vec<Port>,
}

#[derive(Debug)]
struct ContainerList(Vec<Container>);

impl TryFrom<&[u8]> for ContainerList {
    type Error = io::Error;

    fn try_from(bytes: &[u8]) -> io::Result<Self> {
        let responses: Vec<Description> =
            serde_json::from_slice(bytes).map_err(io::Error::other)?;
        let mut containers = Vec::new();
        for response in responses {
            Id::try_from(response.id.as_str())?;
            let name = match response.names.first() {
                Some(name) => name.trim_start_matches('/').to_string(),
                None => response.id.get(..12).unwrap_or(&response.id).to_string(),
            };
            let mut ports = Vec::new();
            for port in response.ports {
                let Some(host) = port.host else {
                    continue;
                };
                if host == 0 || !matches!(port.ip.as_str(), "" | "0.0.0.0" | "::") {
                    continue;
                }
                ports.push(Port {
                    host,
                    guest: port.guest,
                    protocol: port.protocol,
                });
            }
            ports.sort();
            ports.dedup();
            let mut dependencies = Vec::new();
            if let Some(value) = response.labels.get("com.docker.compose.depends_on") {
                for item in value.split(',') {
                    let mut fields = item.split(':');
                    let service = fields.next().unwrap_or_default().trim();
                    if service.is_empty() {
                        continue;
                    }
                    let condition = match fields.next() {
                        Some("service_healthy") => Condition::Healthy,
                        Some("service_completed_successfully") => Condition::Completed,
                        _ => Condition::Started,
                    };
                    dependencies.push(Dependency {
                        service: service.into(),
                        condition,
                    });
                }
            }
            containers.push(Container {
                id: response.id,
                name,
                image: response.image,
                state: response.state,
                status: response.status,
                project: response
                    .labels
                    .get("com.docker.compose.project")
                    .cloned()
                    .unwrap_or_default(),
                service: response
                    .labels
                    .get("com.docker.compose.service")
                    .cloned()
                    .unwrap_or_default(),
                dependencies,
                ports,
            });
        }
        containers.sort_by(|left, right| {
            left.project
                .cmp(&right.project)
                .then_with(|| left.name.cmp(&right.name))
        });
        Ok(Self(containers))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dependency {
    pub service: String,
    pub condition: Condition,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Condition {
    Started,
    Healthy,
    Completed,
}

#[derive(Deserialize)]
struct Readiness {
    #[serde(rename = "State")]
    state: RunState,
}

#[derive(Deserialize)]
pub(crate) struct RunState {
    #[serde(rename = "Running")]
    pub(crate) running: bool,
    #[serde(rename = "Status")]
    pub(crate) status: String,
    #[serde(rename = "ExitCode", default)]
    pub(crate) exit_code: i32,
    #[serde(rename = "Health", default)]
    pub(crate) health: Option<Health>,
}

#[derive(Deserialize)]
pub(crate) struct Health {
    #[serde(rename = "Status")]
    pub(crate) status: String,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Port {
    pub host: u16,
    pub guest: u16,
    pub protocol: String,
}

#[derive(Deserialize)]
struct Description {
    #[serde(rename = "Id")]
    id: String,
    #[serde(rename = "Names", default)]
    names: Vec<String>,
    #[serde(rename = "Image")]
    image: String,
    #[serde(rename = "State")]
    state: String,
    #[serde(rename = "Status", default)]
    status: String,
    #[serde(rename = "Labels", default)]
    labels: BTreeMap<String, String>,
    #[serde(rename = "Ports", default)]
    ports: Vec<Binding>,
}

#[derive(Deserialize)]
struct Binding {
    #[serde(rename = "PublicPort")]
    host: Option<u16>,
    #[serde(rename = "PrivatePort")]
    guest: u16,
    #[serde(rename = "Type")]
    protocol: String,
    #[serde(rename = "IP", default)]
    ip: String,
}

pub(crate) struct Id<'a>(pub(crate) &'a str);

impl<'a> TryFrom<&'a str> for Id<'a> {
    type Error = io::Error;

    fn try_from(value: &'a str) -> io::Result<Self> {
        if value.len() < 12
            || value.len() > 64
            || !value.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid container ID",
            ));
        }
        Ok(Self(value))
    }
}

#[derive(Deserialize)]
struct Inspection {
    #[serde(rename = "Config")]
    config: Configuration,
}

#[derive(Deserialize)]
struct Configuration {
    #[serde(rename = "Tty", default)]
    tty: bool,
}

#[derive(Debug)]
pub struct Output(pub String);

impl TryFrom<(&[u8], bool)> for Output {
    type Error = io::Error;

    fn try_from((bytes, tty): (&[u8], bool)) -> io::Result<Self> {
        if tty {
            return Ok(Self(String::from_utf8_lossy(bytes).into_owned()));
        }
        let mut output = Vec::new();
        let mut cursor = 0;
        while cursor < bytes.len() {
            let remaining = &bytes[cursor..];
            if remaining.len() < 8 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "truncated Docker log header",
                ));
            }
            if remaining[0] > 2 || remaining[1..4] != [0, 0, 0] {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid Docker log frame",
                ));
            }
            let length =
                u32::from_be_bytes([remaining[4], remaining[5], remaining[6], remaining[7]])
                    as usize;
            if length > remaining.len() - 8 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "truncated Docker log frame",
                ));
            }
            output.extend_from_slice(&remaining[8..8 + length]);
            cursor += 8 + length;
        }
        Ok(Self(String::from_utf8_lossy(&output).into_owned()))
    }
}

#[cfg(test)]
mod tests;

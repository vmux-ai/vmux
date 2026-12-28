use std::collections::HashMap;
use std::io::{BufRead, BufReader, ErrorKind, Read};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use serde::Deserialize;
use vmux_ecs::channel::ChannelSender;
use vmux_job::process::{OwnedProcessGroup, OwnedProcessGroupIo};

use super::repository::{GitHubCli, GitRepository};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultRepository {
    pub name: String,
    pub url: String,
    pub private: bool,
    pub empty: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepositoryVisibility {
    Private,
    Public,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GhRepository {
    name_with_owner: String,
    is_private: bool,
    url: String,
    is_empty: bool,
}

#[derive(Deserialize)]
struct GhAuthStatus {
    hosts: HashMap<String, Vec<GhAuthAccount>>,
}

#[derive(Deserialize)]
struct GhAuthAccount {
    login: String,
}

#[derive(Deserialize)]
struct GhViewerResponse {
    data: GhViewerData,
}

#[derive(Deserialize)]
struct GhViewerData {
    viewer: GhViewer,
}

#[derive(Deserialize)]
struct GhViewer {
    login: String,
    organizations: GhOrganizations,
}

#[derive(Deserialize)]
struct GhOrganizations {
    nodes: Vec<GhOrganization>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GhOrganization {
    login: String,
    viewer_can_create_repositories: bool,
}

pub(super) struct GitHubAuthProcess(Command);

impl GitHubAuthProcess {
    const MAX_RETAINED_LINES: usize = 256;

    pub(super) fn new(command: Command) -> Self {
        Self(command)
    }

    pub(super) fn run<F, C>(mut self, progress: &mut F, canceled: &C) -> Result<(), String>
    where
        F: FnMut(String),
        C: Fn() -> bool,
    {
        self.0
            .env("BROWSER", "/usr/bin/true")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = OwnedProcessGroup::spawn(&mut self.0)
            .map_err(|error| format!("failed to run gh: {error}"))?;
        let stdout = OwnedProcessGroupIo::child_mut(&mut child)
            .stdout
            .take()
            .ok_or_else(|| "failed to read gh output".to_string())?;
        let stderr = OwnedProcessGroupIo::child_mut(&mut child)
            .stderr
            .take()
            .ok_or_else(|| "failed to read gh errors".to_string())?;
        let (sender, receiver) = ChannelSender::unbounded();
        let mut lines = Vec::new();
        let mut reported_code = false;
        let status = thread::scope(|scope| {
            let stdout_sender = sender.clone();
            scope.spawn(move || ProcessLineStream(stdout).forward(stdout_sender));
            scope.spawn(move || ProcessLineStream(stderr).forward(sender));
            loop {
                if canceled() {
                    OwnedProcessGroupIo::kill_and_reap(&mut child);
                    return Err("GitHub authorization canceled".to_string());
                }
                let mut received = false;
                for line in receiver.drain() {
                    received = true;
                    if !reported_code && let Some(code) = GitHubDeviceCode::extract(&line) {
                        progress(code.0);
                        reported_code = true;
                    }
                    if lines.len() >= Self::MAX_RETAINED_LINES {
                        lines.remove(0);
                    }
                    lines.push(line);
                }
                match OwnedProcessGroupIo::child_mut(&mut child).try_wait() {
                    Ok(Some(status)) => {
                        OwnedProcessGroupIo::kill_and_reap(&mut child);
                        return Ok(status);
                    }
                    Ok(None) => {
                        if !received {
                            thread::sleep(Duration::from_millis(20));
                        }
                    }
                    Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                    Err(error) => {
                        OwnedProcessGroupIo::kill_and_reap(&mut child);
                        return Err(format!("failed to wait for gh: {error}"));
                    }
                }
            }
        })?;
        for line in receiver.drain() {
            if !reported_code && let Some(code) = GitHubDeviceCode::extract(&line) {
                progress(code.0);
                reported_code = true;
            }
            if lines.len() >= Self::MAX_RETAINED_LINES {
                lines.remove(0);
            }
            lines.push(line);
        }
        if status.success() {
            Ok(())
        } else {
            let message = lines
                .into_iter()
                .rev()
                .find(|line| !line.trim().is_empty())
                .unwrap_or_else(|| "GitHub authorization failed".to_string());
            Err(message)
        }
    }
}

struct ProcessLineStream<R>(R);

impl<R: Read> ProcessLineStream<R> {
    const MAX_LINE_BYTES: u64 = 16 * 1024;

    fn forward(self, sender: ChannelSender<String>) {
        let mut reader = BufReader::new(self.0);
        let mut buf = Vec::new();
        while Read::by_ref(&mut reader)
            .take(Self::MAX_LINE_BYTES)
            .read_until(b'\n', &mut buf)
            .unwrap_or(0)
            > 0
        {
            while matches!(buf.last(), Some(b'\n' | b'\r')) {
                buf.pop();
            }
            let line = String::from_utf8_lossy(&buf).into_owned();
            buf.clear();
            if sender.send(line).is_err() {
                break;
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct GitHubDeviceCode(pub(super) String);

impl GitHubDeviceCode {
    pub(super) fn extract(line: &str) -> Option<Self> {
        line.split(|character: char| !(character.is_ascii_alphanumeric() || character == '-'))
            .find(|token| {
                let bytes = token.as_bytes();
                bytes.len() == 9
                    && bytes[4] == b'-'
                    && bytes.iter().enumerate().all(|(index, byte)| {
                        index == 4 || byte.is_ascii_uppercase() || byte.is_ascii_digit()
                    })
            })
            .map(|token| Self(token.to_string()))
    }
}

pub(super) struct GitHubConnect {
    host: &'static str,
}

impl GitHubConnect {
    pub(super) fn github() -> Self {
        Self { host: "github.com" }
    }

    pub(super) fn run_with_progress<F, C>(
        &self,
        mut progress: F,
        canceled: C,
    ) -> Result<String, String>
    where
        F: FnMut(String),
        C: Fn() -> bool,
    {
        let has_saved_account = GitHubAccountQuery { host: self.host }.has_saved_account()?;
        let mut command = GitHubCli::command()?;
        if has_saved_account {
            command.args([
                "auth",
                "refresh",
                "--hostname",
                self.host,
                "--reset-scopes",
                "--clipboard",
            ]);
        } else {
            command.args([
                "auth",
                "login",
                "--hostname",
                self.host,
                "--git-protocol",
                "https",
                "--web",
                "--clipboard",
                "--skip-ssh-key",
            ]);
        }
        GitHubAuthProcess::new(command).run(&mut progress, &canceled)?;
        if canceled() {
            return Err("GitHub authorization canceled".to_string());
        }
        let output = GitHubCli::command()?
            .args(["api", "user", "--jq", ".login"])
            .output()
            .map_err(|error| format!("failed to run gh: {error}"))?;
        GitRepository::output_text(output)
    }
}

pub(super) struct GitHubAccountQuery {
    host: &'static str,
}

impl GitHubAccountQuery {
    const VIEWER_QUERY: &'static str = "query { viewer { login organizations(first: 100) { nodes { login viewerCanCreateRepositories } } } }";

    pub(super) fn github() -> Self {
        Self { host: "github.com" }
    }

    pub(super) fn identity_and_repositories(
        &self,
    ) -> Result<(String, Vec<String>, Vec<VaultRepository>), String> {
        if !self.has_saved_account()? {
            return Ok((String::new(), Vec::new(), Vec::new()));
        }
        let mut command = GitHubCli::command()?;
        command
            .args(["api", "graphql", "-f"])
            .arg(format!("query={}", Self::VIEWER_QUERY));
        let output = command
            .output()
            .map_err(|error| format!("failed to run gh: {error}"))?;
        let source = GitRepository::output_text(output)?;
        let GraphQlOwners { owner, owners } = GraphQlOwners::try_from(source.as_str())?;
        let mut repositories = Vec::new();
        for repository_owner in &owners {
            let output = GitHubCli::command()?
                .args([
                    "repo",
                    "list",
                    repository_owner,
                    "--limit",
                    "100",
                    "--json",
                    "nameWithOwner,isPrivate,url,isEmpty",
                ])
                .output()
                .map_err(|error| format!("failed to run gh: {error}"))?;
            let Ok(source) = GitRepository::output_text(output) else {
                continue;
            };
            repositories.extend(
                serde_json::from_str::<Vec<GhRepository>>(&source)
                    .map_err(|error| error.to_string())?
                    .into_iter()
                    .map(|repository| VaultRepository {
                        name: repository.name_with_owner,
                        url: repository.url,
                        private: repository.is_private,
                        empty: repository.is_empty,
                    }),
            );
        }
        repositories.sort_by(|left, right| {
            right
                .empty
                .cmp(&left.empty)
                .then_with(|| left.name.cmp(&right.name))
        });
        Ok((owner, owners, repositories))
    }

    fn has_saved_account(&self) -> Result<bool, String> {
        let output = GitHubCli::command()?
            .args(["auth", "status", "--hostname", self.host, "--json", "hosts"])
            .output()
            .map_err(|error| format!("failed to run gh: {error}"))?;
        let source = String::from_utf8_lossy(&output.stdout);
        SavedGitHubAccount::try_from(source.as_ref()).map(|saved| saved.0)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct GraphQlOwners {
    pub(super) owner: String,
    pub(super) owners: Vec<String>,
}

impl TryFrom<&str> for GraphQlOwners {
    type Error = String;

    fn try_from(source: &str) -> Result<Self, Self::Error> {
        let viewer = serde_json::from_str::<GhViewerResponse>(source)
            .map_err(|error| error.to_string())?
            .data
            .viewer;
        let owner = viewer.login;
        let mut owners = vec![owner.clone()];
        owners.extend(
            viewer
                .organizations
                .nodes
                .into_iter()
                .filter(|organization| organization.viewer_can_create_repositories)
                .map(|organization| organization.login),
        );
        owners.sort();
        owners.dedup();
        if let Some(index) = owners.iter().position(|candidate| candidate == &owner) {
            owners.swap(0, index);
        }
        Ok(Self { owner, owners })
    }
}

pub(super) struct SavedGitHubAccount(pub(super) bool);

impl TryFrom<&str> for SavedGitHubAccount {
    type Error = String;

    fn try_from(source: &str) -> Result<Self, Self::Error> {
        let status =
            serde_json::from_str::<GhAuthStatus>(source).map_err(|error| error.to_string())?;
        Ok(Self(status.hosts.get("github.com").is_some_and(
            |accounts| accounts.iter().any(|account| !account.login.is_empty()),
        )))
    }
}

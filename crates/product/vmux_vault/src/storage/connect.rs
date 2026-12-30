use std::collections::HashMap;
use std::io::{BufRead, BufReader, ErrorKind, Read};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::Duration;

use serde::Deserialize;
use vmux_ecs::channel::ChannelSender;
use vmux_job::process::{OwnedProcessGroup, OwnedProcessGroupIo};

use super::repository::GitHubCli;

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

pub(super) struct GitHubAuthProcess<'a, F, C> {
    pub(super) command: Command,
    pub(super) progress: &'a mut F,
    pub(super) canceled: &'a C,
}

impl<F, C> GitHubAuthProcess<'_, F, C> {
    const MAX_RETAINED_LINES: usize = 256;
}

impl<F, C> TryFrom<GitHubAuthProcess<'_, F, C>> for ()
where
    F: FnMut(String),
    C: Fn() -> bool,
{
    type Error = String;

    fn try_from(mut process: GitHubAuthProcess<'_, F, C>) -> Result<Self, String> {
        process
            .command
            .env("BROWSER", "/usr/bin/true")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = OwnedProcessGroup::spawn(&mut process.command)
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
        let canceled = process.canceled;
        let progress = process.progress;
        let status = thread::scope(|scope| {
            let stdout_sender = sender.clone();
            scope.spawn(move || {
                let _ =
                    ProcessLineStream::from(stdout).try_for_each(|line| stdout_sender.send(line));
            });
            scope.spawn(move || {
                let _ = ProcessLineStream::from(stderr).try_for_each(|line| sender.send(line));
            });
            loop {
                if canceled() {
                    OwnedProcessGroupIo::kill_and_reap(&mut child);
                    return Err("GitHub authorization canceled".to_string());
                }
                let mut received = false;
                for line in receiver.drain() {
                    received = true;
                    if !reported_code && let Ok(code) = GitHubDeviceCode::try_from(line.as_str()) {
                        progress(code.0);
                        reported_code = true;
                    }
                    if lines.len() >= GitHubAuthProcess::<F, C>::MAX_RETAINED_LINES {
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
            if !reported_code && let Ok(code) = GitHubDeviceCode::try_from(line.as_str()) {
                progress(code.0);
                reported_code = true;
            }
            if lines.len() >= GitHubAuthProcess::<F, C>::MAX_RETAINED_LINES {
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

struct ProcessLineStream<R> {
    reader: BufReader<R>,
    buf: Vec<u8>,
}

impl<R: Read> From<R> for ProcessLineStream<R> {
    fn from(reader: R) -> Self {
        Self {
            reader: BufReader::new(reader),
            buf: Vec::new(),
        }
    }
}

impl<R: Read> Iterator for ProcessLineStream<R> {
    type Item = String;

    fn next(&mut self) -> Option<Self::Item> {
        const MAX_LINE_BYTES: u64 = 16 * 1024;
        let count = Read::by_ref(&mut self.reader)
            .take(MAX_LINE_BYTES)
            .read_until(b'\n', &mut self.buf)
            .unwrap_or(0);
        if count == 0 {
            return None;
        }
        while matches!(self.buf.last(), Some(b'\n' | b'\r')) {
            self.buf.pop();
        }
        let line = String::from_utf8_lossy(&self.buf).into_owned();
        self.buf.clear();
        Some(line)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct GitHubDeviceCode(pub(super) String);

impl TryFrom<&str> for GitHubDeviceCode {
    type Error = ();

    fn try_from(line: &str) -> Result<Self, Self::Error> {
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
            .ok_or(())
    }
}

pub(crate) struct GitHubConnect<F, C> {
    pub(crate) host: &'static str,
    pub(crate) progress: F,
    pub(crate) canceled: C,
}

impl<F, C> TryFrom<GitHubConnect<F, C>> for String
where
    F: FnMut(String),
    C: Fn() -> bool,
{
    type Error = String;

    fn try_from(mut connect: GitHubConnect<F, C>) -> Result<Self, Self::Error> {
        let has_saved_account =
            SavedGitHubAccount::try_from(&GitHubAccountQuery { host: connect.host })?.0;
        let mut command = Command::try_from(GitHubCli::try_from(())?)?;
        if has_saved_account {
            command.args([
                "auth",
                "refresh",
                "--hostname",
                connect.host,
                "--reset-scopes",
                "--clipboard",
            ]);
        } else {
            command.args([
                "auth",
                "login",
                "--hostname",
                connect.host,
                "--git-protocol",
                "https",
                "--web",
                "--clipboard",
                "--skip-ssh-key",
            ]);
        }
        <()>::try_from(GitHubAuthProcess {
            command,
            progress: &mut connect.progress,
            canceled: &connect.canceled,
        })?;
        if (connect.canceled)() {
            return Err("GitHub authorization canceled".to_string());
        }
        let output = Command::try_from(GitHubCli::try_from(())?)?
            .args(["api", "user", "--jq", ".login"])
            .output()
            .map_err(|error| format!("failed to run gh: {error}"))?;
        let stdout = Self::from_utf8_lossy(&output.stdout).trim().to_string();
        if output.status.success() {
            return Ok(stdout);
        }
        let stderr = Self::from_utf8_lossy(&output.stderr).trim().to_string();
        if stderr.is_empty() {
            Err(stdout)
        } else {
            Err(stderr)
        }
    }
}

pub(super) struct GitHubAccountQuery {
    host: &'static str,
}

impl GitHubAccountQuery {
    const VIEWER_QUERY: &'static str = "query { viewer { login organizations(first: 100) { nodes { login viewerCanCreateRepositories } } } }";
}

impl Default for GitHubAccountQuery {
    fn default() -> Self {
        Self { host: "github.com" }
    }
}

impl TryFrom<&GitHubAccountQuery> for (String, Vec<String>, Vec<VaultRepository>) {
    type Error = String;

    fn try_from(query: &GitHubAccountQuery) -> Result<Self, Self::Error> {
        let output_text = |output: Output| -> Result<String, String> {
            let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if output.status.success() {
                return Ok(stdout);
            }
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            if stderr.is_empty() {
                Err(stdout)
            } else {
                Err(stderr)
            }
        };
        if !SavedGitHubAccount::try_from(query)?.0 {
            return Ok((String::new(), Vec::new(), Vec::new()));
        }
        let mut command = Command::try_from(GitHubCli::try_from(())?)?;
        command
            .args(["api", "graphql", "-f"])
            .arg(format!("query={}", GitHubAccountQuery::VIEWER_QUERY));
        let output = command
            .output()
            .map_err(|error| format!("failed to run gh: {error}"))?;
        let source = output_text(output)?;
        let GraphQlOwners { owner, owners } = GraphQlOwners::try_from(source.as_str())?;
        let mut repositories = Vec::new();
        for repository_owner in &owners {
            let output = Command::try_from(GitHubCli::try_from(())?)?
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
            let Ok(source) = output_text(output) else {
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
}

impl TryFrom<&GitHubAccountQuery> for SavedGitHubAccount {
    type Error = String;

    fn try_from(query: &GitHubAccountQuery) -> Result<Self, Self::Error> {
        let output = Command::try_from(GitHubCli::try_from(())?)?
            .args([
                "auth",
                "status",
                "--hostname",
                query.host,
                "--json",
                "hosts",
            ])
            .output()
            .map_err(|error| format!("failed to run gh: {error}"))?;
        let source = String::from_utf8_lossy(&output.stdout);
        Self::try_from(source.as_ref())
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

use std::error::Error;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::result;
use std::str;

use vmux_path::GitCheckoutRoot;

use crate::Result;
use crate::environment::{CommandSpec, Environment};
use std::process::Command;

pub(crate) struct WorktreeInspector {
    pub(crate) is_linked: bool,
    pub(crate) current_branch: Option<String>,
    pub(crate) owner: String,
    pub(crate) repo: String,
}

impl From<(&Path, &Environment)> for WorktreeInspector {
    fn from((root, env): (&Path, &Environment)) -> Self {
        let primary = GitCheckoutRoot::primary_for_checkout(root);
        let is_linked = root.join(".git").is_file() || primary != root;
        let current_branch = GitStdout::from((
            root,
            env,
            ["symbolic-ref", "--quiet", "--short", "HEAD"].as_slice(),
        ))
        .0
        .filter(|value| !value.is_empty());
        let (owner, repo) =
            GitStdout::from((root, env, ["remote", "get-url", "origin"].as_slice()))
                .0
                .and_then(|url| RemoteSlug::try_from(url.as_str()).ok())
                .map(|slug| (slug.owner, slug.repo))
                .unwrap_or_else(|| {
                    let name = primary
                        .file_name()
                        .and_then(OsStr::to_str)
                        .filter(|value| !value.is_empty())
                        .unwrap_or("vmux")
                        .to_owned();
                    let owner = if name == "vmux" { "vmux-ai" } else { "local" };
                    (owner.to_owned(), name)
                });
        Self {
            is_linked,
            current_branch,
            owner,
            repo,
        }
    }
}

struct GitStdout(Option<String>);

impl From<(&Path, &Environment, &[&str])> for GitStdout {
    fn from((root, env, args): (&Path, &Environment, &[&str])) -> Self {
        let mut command = Command::from(CommandSpec(&env, "git", root));
        command.args(args);
        let Ok(output) = command.output() else {
            return Self(None);
        };
        if !output.status.success() {
            return Self(None);
        }
        Self(
            String::from_utf8(output.stdout)
                .ok()
                .map(|text| text.trim().to_owned()),
        )
    }
}

pub(crate) struct ListedWorktrees(pub(crate) Vec<(Option<String>, PathBuf)>);

impl From<(&Path, &Environment)> for ListedWorktrees {
    fn from((root, env): (&Path, &Environment)) -> Self {
        let mut command = Command::from(CommandSpec(&env, "git", root));
        command.args(["worktree", "list", "--porcelain", "-z"]);
        let Ok(output) = command.output() else {
            return Self(Vec::new());
        };
        if !output.status.success() {
            return Self(Vec::new());
        }
        let Ok(text) = str::from_utf8(&output.stdout) else {
            return Self(Vec::new());
        };
        let mut items = Vec::new();
        let mut path = None::<PathBuf>;
        let mut branch = None::<String>;
        for entry in text.split('\0') {
            if let Some(value) = entry.strip_prefix("worktree ") {
                path = Some(PathBuf::from(value));
            } else if let Some(value) = entry.strip_prefix("branch refs/heads/") {
                branch = Some(value.to_owned());
            } else if entry.is_empty()
                && let Some(wt_path) = path.take()
            {
                items.push((branch.take(), wt_path));
            }
        }
        Self(items)
    }
}

pub(crate) struct CreatedWorktree(pub(crate) PathBuf);

impl TryFrom<(&Path, &Environment, &Path, &str)> for CreatedWorktree {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (root, env, destination, branch): (&Path, &Environment, &Path, &str),
    ) -> Result<Self> {
        let parent = destination
            .parent()
            .ok_or("Worktree destination has no parent directory")?;
        fs::create_dir_all(parent)?;
        let local_ref = format!("refs/heads/{branch}");
        let mut command = Command::from(CommandSpec(&env, "git", root));
        command.args(["worktree", "add"]).arg(destination);
        let mut check_local = Command::from(CommandSpec(&env, "git", root));
        check_local.args(["show-ref", "--verify", "--quiet", &local_ref]);
        let mut check_origin = Command::from(CommandSpec(&env, "git", root));
        check_origin.args([
            "show-ref",
            "--verify",
            "--quiet",
            "refs/remotes/origin/main",
        ]);
        if check_local
            .output()
            .is_ok_and(|output| output.status.success())
        {
            command.arg(branch);
        } else if check_origin
            .output()
            .is_ok_and(|output| output.status.success())
        {
            command.args(["-b", branch, "origin/main"]);
        } else {
            command.args(["-b", branch]);
        }
        let output = command.output()?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!("Failed to create worktree: {}", stderr.trim()).into());
        }
        Ok(Self(destination.canonicalize()?))
    }
}

pub(crate) struct RemoteSlug {
    pub(crate) owner: String,
    pub(crate) repo: String,
}

impl TryFrom<&str> for RemoteSlug {
    type Error = ();

    fn try_from(url: &str) -> result::Result<Self, ()> {
        let trimmed = url.trim().trim_end_matches('/');
        let trimmed = trimmed.strip_suffix(".git").unwrap_or(trimmed);
        let path = if let Some((_, rest)) = trimmed.split_once("://") {
            rest.split_once('/').ok_or(())?.1
        } else if !trimmed.starts_with('/')
            && let Some((host, rest)) = trimmed.split_once(':')
            && !host.contains('/')
        {
            rest
        } else {
            return Err(());
        };
        let segments: Vec<&str> = path
            .split('/')
            .filter(|segment| !segment.is_empty())
            .collect();
        if segments.len() < 2 {
            return Err(());
        }
        let owner = segments[segments.len() - 2];
        let repo = segments[segments.len() - 1];
        if SafeSegment::try_from(owner).is_ok() && SafeSegment::try_from(repo).is_ok() {
            Ok(Self {
                owner: owner.to_owned(),
                repo: repo.to_owned(),
            })
        } else {
            Err(())
        }
    }
}

struct SafeSegment;

impl TryFrom<&str> for SafeSegment {
    type Error = ();

    fn try_from(value: &str) -> result::Result<Self, ()> {
        if !value.is_empty()
            && value != "."
            && value != ".."
            && value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        {
            Ok(Self)
        } else {
            Err(())
        }
    }
}

pub(crate) struct BranchName(pub(crate) String);

impl TryFrom<&str> for BranchName {
    type Error = String;

    fn try_from(input: &str) -> result::Result<Self, String> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err("Branch name cannot be empty.".into());
        }
        if matches!(trimmed, "." | "..")
            || trimmed.starts_with(['-', '/', '.'])
            || trimmed.ends_with(['/', '.'])
            || trimmed.ends_with(".lock")
            || trimmed.contains("..")
            || trimmed.contains("//")
            || trimmed.contains("@{")
            || trimmed.chars().any(|ch| {
                ch.is_whitespace()
                    || ch.is_control()
                    || matches!(ch, '\\' | '~' | '^' | ':' | '?' | '*' | '[')
            })
        {
            return Err(format!("Invalid branch name: {trimmed}"));
        }
        Ok(Self(trimmed.to_owned()))
    }
}

pub(crate) struct ManagedWorktree<'a> {
    pub(crate) home: &'a Path,
    pub(crate) owner: &'a str,
    pub(crate) repo: &'a str,
    pub(crate) branch: &'a str,
}

impl From<ManagedWorktree<'_>> for PathBuf {
    fn from(spec: ManagedWorktree<'_>) -> Self {
        let leaf = spec.branch.replace('/', "-");
        spec.home
            .join(".vmux/worktrees")
            .join(spec.owner)
            .join(spec.repo)
            .join(leaf)
    }
}

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use vmux_job::Job;
use vmux_job::blocking::Lane;
use vmux_path::GitCheckoutRoot;

use crate::Result;
use crate::environment::Environment;

pub(crate) struct WorktreeInspector<'a> {
    pub(crate) root: &'a Path,
    pub(crate) env: &'a Environment,
}

impl WorktreeInspector<'_> {
    pub(crate) fn inspect_context(&self) -> (bool, Option<String>, String, String) {
        let primary = GitCheckoutRoot::primary_for_checkout(self.root);
        let is_linked = self.root.join(".git").is_file() || primary != self.root;
        let current_branch = GitStdoutJob {
            root: self.root.to_path_buf(),
            env: self.env.clone(),
            args: &["symbolic-ref", "--quiet", "--short", "HEAD"],
        }
        .run()
        .filter(|value| !value.is_empty());
        let (owner, repo) = GitStdoutJob {
            root: self.root.to_path_buf(),
            env: self.env.clone(),
            args: &["remote", "get-url", "origin"],
        }
        .run()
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
        (is_linked, current_branch, owner, repo)
    }

    pub(crate) fn list_worktrees(&self) -> Vec<(Option<String>, PathBuf)> {
        ListWorktreesJob {
            root: self.root.to_path_buf(),
            env: self.env.clone(),
        }
        .run()
    }

    pub(crate) fn create(&self, destination: &Path, branch: &str) -> Result<PathBuf> {
        CreateWorktreeJob {
            root: self.root.to_path_buf(),
            env: self.env.clone(),
            destination: destination.to_path_buf(),
            branch: branch.to_owned(),
        }
        .run()
    }
}

#[derive(Clone)]
struct GitStdoutJob {
    root: PathBuf,
    env: Environment,
    args: &'static [&'static str],
}

impl Job for GitStdoutJob {
    type Output = Option<String>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        let mut command = self.env.command("git", &self.root);
        command.args(self.args);
        let output = command.output().ok()?;
        if !output.status.success() {
            return None;
        }
        String::from_utf8(output.stdout)
            .ok()
            .map(|text| text.trim().to_owned())
    }
}

#[derive(Clone)]
struct ListWorktreesJob {
    root: PathBuf,
    env: Environment,
}

impl Job for ListWorktreesJob {
    type Output = Vec<(Option<String>, PathBuf)>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        let mut command = self.env.command("git", &self.root);
        command.args(["worktree", "list", "--porcelain", "-z"]);
        let Ok(output) = command.output() else {
            return Vec::new();
        };
        if !output.status.success() {
            return Vec::new();
        }
        let Ok(text) = std::str::from_utf8(&output.stdout) else {
            return Vec::new();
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
        items
    }
}

#[derive(Clone)]
struct CreateWorktreeJob {
    root: PathBuf,
    env: Environment,
    destination: PathBuf,
    branch: String,
}

impl Job for CreateWorktreeJob {
    type Output = Result<PathBuf>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        let parent = self
            .destination
            .parent()
            .ok_or("Worktree destination has no parent directory")?;
        fs::create_dir_all(parent)?;
        let local_ref = format!("refs/heads/{}", self.branch);
        let mut command = self.env.command("git", &self.root);
        command.args(["worktree", "add"]).arg(&self.destination);
        let mut check_local = self.env.command("git", &self.root);
        check_local.args(["show-ref", "--verify", "--quiet", &local_ref]);
        let mut check_origin = self.env.command("git", &self.root);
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
            command.arg(&self.branch);
        } else if check_origin
            .output()
            .is_ok_and(|output| output.status.success())
        {
            command.args(["-b", &self.branch, "origin/main"]);
        } else {
            command.args(["-b", &self.branch]);
        }
        let output = command.output()?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!("Failed to create worktree: {}", stderr.trim()).into());
        }
        Ok(self.destination.canonicalize()?)
    }
}

pub(crate) struct RemoteSlug {
    pub(crate) owner: String,
    pub(crate) repo: String,
}

impl TryFrom<&str> for RemoteSlug {
    type Error = ();

    fn try_from(url: &str) -> std::result::Result<Self, ()> {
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

    fn try_from(value: &str) -> std::result::Result<Self, ()> {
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

    fn try_from(input: &str) -> std::result::Result<Self, String> {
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

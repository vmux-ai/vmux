use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use vmux_path::GitCheckoutRoot;

use crate::Result;
use crate::environment::Environment;

pub(crate) struct SetupWorktree;

impl SetupWorktree {
    pub(crate) fn inspect_context(
        root: &Path,
        env: &Environment,
    ) -> (bool, Option<String>, String, String) {
        let primary = GitCheckoutRoot::primary_for_checkout(root);
        let is_linked = root.join(".git").is_file() || primary != root;
        let current_branch =
            Self::git_stdout(root, env, &["symbolic-ref", "--quiet", "--short", "HEAD"])
                .filter(|value| !value.is_empty());
        let (owner, repo) = Self::git_stdout(root, env, &["remote", "get-url", "origin"])
            .and_then(|url| Self::parse_remote_slug(&url))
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

    pub(crate) fn list_worktrees(root: &Path, env: &Environment) -> Vec<(Option<String>, PathBuf)> {
        let mut command = env.command("git", root);
        command.args(["worktree", "list", "--porcelain", "-z"]);
        let Ok(output) = command.output() else {
            return Vec::new();
        };
        if !output.status.success() {
            return Vec::new();
        }
        let Ok(text) = str::from_utf8(&output.stdout) else {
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

    pub(crate) fn create(
        root: &Path,
        env: &Environment,
        destination: &Path,
        branch: &str,
    ) -> Result<PathBuf> {
        let parent = destination
            .parent()
            .ok_or("Worktree destination has no parent directory")?;
        fs::create_dir_all(parent)?;
        let local_ref = format!("refs/heads/{branch}");
        let mut command = env.command("git", root);
        command.args(["worktree", "add"]).arg(destination);
        if Self::git_succeeds(root, env, &["show-ref", "--verify", "--quiet", &local_ref]) {
            command.arg(branch);
        } else if Self::git_succeeds(
            root,
            env,
            &[
                "show-ref",
                "--verify",
                "--quiet",
                "refs/remotes/origin/main",
            ],
        ) {
            command.args(["-b", branch, "origin/main"]);
        } else {
            command.args(["-b", branch]);
        }
        let output = command.output()?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!("Failed to create worktree: {}", stderr.trim()).into());
        }
        Ok(destination.canonicalize()?)
    }

    pub(crate) fn parse_remote_slug(url: &str) -> Option<(String, String)> {
        let trimmed = url.trim().trim_end_matches('/');
        let trimmed = trimmed.strip_suffix(".git").unwrap_or(trimmed);
        let path = if let Some((_, rest)) = trimmed.split_once("://") {
            rest.split_once('/')?.1
        } else if !trimmed.starts_with('/')
            && let Some((host, rest)) = trimmed.split_once(':')
            && !host.contains('/')
        {
            rest
        } else {
            return None;
        };
        let segments: Vec<&str> = path
            .split('/')
            .filter(|segment| !segment.is_empty())
            .collect();
        if segments.len() < 2 {
            return None;
        }
        let owner = segments[segments.len() - 2];
        let repo = segments[segments.len() - 1];
        if Self::is_safe_segment(owner) && Self::is_safe_segment(repo) {
            Some((owner.to_owned(), repo.to_owned()))
        } else {
            None
        }
    }

    pub(crate) fn worktree_path(home: &Path, owner: &str, repo: &str, branch: &str) -> PathBuf {
        let leaf = branch.replace('/', "-");
        home.join(".vmux/worktrees")
            .join(owner)
            .join(repo)
            .join(leaf)
    }

    pub(crate) fn validate_branch_name(input: &str) -> std::result::Result<String, String> {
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
        Ok(trimmed.to_owned())
    }

    fn git_stdout(root: &Path, env: &Environment, args: &[&str]) -> Option<String> {
        let mut command = env.command("git", root);
        command.args(args);
        let output = command.output().ok()?;
        if !output.status.success() {
            return None;
        }
        String::from_utf8(output.stdout)
            .ok()
            .map(|text| text.trim().to_owned())
    }

    fn git_succeeds(root: &Path, env: &Environment, args: &[&str]) -> bool {
        let mut command = env.command("git", root);
        command.args(args);
        command.output().is_ok_and(|output| output.status.success())
    }

    fn is_safe_segment(value: &str) -> bool {
        !value.is_empty()
            && value != "."
            && value != ".."
            && value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    }
}

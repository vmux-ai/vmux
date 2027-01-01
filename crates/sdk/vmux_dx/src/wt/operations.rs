use std::error::Error;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::result;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::Order;
use vmux_ecs::cli::CliOutcome;
use vmux_path::{AtomicPublication, GitCheckoutRoot};

use super::{
    BranchName, CleanDisposition, DirtyState, HeadCommit, ManagedWorktree, MergeStatus,
    WorktreeCleanPlanned, WorktreeCleanSpec, WorktreeCreateSpec, WorktreeExecuted, WorktreeHome,
    WorktreeLockState, WorktreePath, WorktreeSet,
};
use crate::Result;
use crate::environment::{CommandSpec, EnvVar, Environment};
use crate::fs_jobs::CreateDirAll;
use std::process::Command;

pub(super) struct OperationsPlugin;

impl Plugin for OperationsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (create, clean).in_set(WorktreeSet::Execute));
    }
}

struct SafeWorktreeName(String);

impl TryFrom<&str> for SafeWorktreeName {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(input: &str) -> Result<Self> {
        let trimmed = input.trim();
        if trimmed.is_empty()
            || matches!(trimmed, "." | "..")
            || trimmed.contains('/')
            || trimmed.contains('\\')
            || !trimmed
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        {
            return Err(format!("Invalid worktree name: `{input}`").into());
        }
        Ok(Self(trimmed.to_owned()))
    }
}

struct ValidBranchName(String);

impl TryFrom<&str> for ValidBranchName {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(input: &str) -> Result<Self> {
        let trimmed = input.trim();
        if trimmed.is_empty()
            || matches!(trimmed, "." | "..")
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
            return Err(format!("Invalid branch name: `{input}`").into());
        }
        Ok(Self(trimmed.to_owned()))
    }
}

struct RepoSlug {
    owner: String,
    repo: String,
}

impl From<(&Path, &Environment)> for RepoSlug {
    fn from((root, env): (&Path, &Environment)) -> Self {
        let mut remote = Command::from(CommandSpec(&env, "git", root));
        remote.args(["remote", "get-url", "origin"]);
        if let Ok(output) = remote.output()
            && output.status.success()
            && let Ok(url) = String::from_utf8(output.stdout)
            && let Ok(slug) = ParsedRemoteSlug::try_from(url.trim())
        {
            return Self {
                owner: slug.owner,
                repo: slug.repo,
            };
        }
        let primary = GitCheckoutRoot::from(root).0;
        let repo = primary
            .file_name()
            .and_then(OsStr::to_str)
            .filter(|value| !value.is_empty())
            .unwrap_or("vmux")
            .to_owned();
        let owner = if repo == "vmux" { "vmux-ai" } else { "local" }.to_owned();
        Self { owner, repo }
    }
}

struct ParsedRemoteSlug {
    owner: String,
    repo: String,
}

impl TryFrom<&str> for ParsedRemoteSlug {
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
        let segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
        if segments.len() < 2 {
            return Err(());
        }
        let owner = segments[segments.len() - 2];
        let repo = segments[segments.len() - 1];
        if SafeWorktreeName::try_from(owner).is_ok() && SafeWorktreeName::try_from(repo).is_ok() {
            Ok(Self {
                owner: owner.to_owned(),
                repo: repo.to_owned(),
            })
        } else {
            Err(())
        }
    }
}

struct InstalledPrePushHook;

impl TryFrom<(&Path, &Environment)> for InstalledPrePushHook {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((worktree, env): (&Path, &Environment)) -> Result<Self> {
        let mut command = Command::from(CommandSpec(&env, "git", worktree));
        command.args(["rev-parse", "--path-format=absolute", "--git-common-dir"]);
        let output = command.output()?;
        if !output.status.success() {
            return Err("Failed to resolve git common dir for hook installation".into());
        }
        let common_dir = PathBuf::from(String::from_utf8(output.stdout)?.trim());
        let hooks_dir = common_dir.join("hooks");
        CreateDirAll::try_from(hooks_dir.clone())?;
        let hook_path = hooks_dir.join("pre-push");
        AtomicPublication::from((
            hook_path.as_ref(),
            b"#!/bin/sh\nexec \"$(git rev-parse --show-toplevel)/scripts/hooks/pre-push\" \"$@\"\n"
                .as_slice(),
            0o755,
        ))
        .result?;
        Ok(Self)
    }
}

struct CreatedWorktreeSpec<'a> {
    request: &'a WorktreeCreateSpec,
    home: PathBuf,
}

struct CreatedWorktreeResult {
    path: PathBuf,
    branch: String,
    head: String,
}

impl TryFrom<CreatedWorktreeSpec<'_>> for CreatedWorktreeResult {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(spec: CreatedWorktreeSpec<'_>) -> Result<Self> {
        let safe_name = SafeWorktreeName::try_from(spec.request.name.as_str())?.0;
        let branch = ValidBranchName::try_from(spec.request.branch.as_str())?.0;
        let env = Environment::default();
        let slug = RepoSlug::from((spec.request.root.as_path(), &env));
        let destination = spec
            .home
            .join(".vmux/worktrees")
            .join(&slug.owner)
            .join(&slug.repo)
            .join(&safe_name);

        if destination.exists() {
            return Err(format!("Worktree path already exists: {}", destination.display()).into());
        }
        let mut branch_check = Command::from(CommandSpec(&env, "git", &spec.request.root));
        branch_check.args([
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ]);
        if branch_check
            .output()
            .is_ok_and(|output| output.status.success())
        {
            return Err(format!("Branch already exists: {branch}").into());
        }
        let mut base_check = Command::from(CommandSpec(&env, "git", &spec.request.root));
        base_check.args([
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{}^{{commit}}", spec.request.base_ref),
        ]);
        if !base_check
            .output()
            .is_ok_and(|output| output.status.success())
        {
            return Err(format!("Base ref does not exist: {}", spec.request.base_ref).into());
        }

        let parent = destination
            .parent()
            .ok_or("Worktree destination has no parent directory")?;
        CreateDirAll::try_from(parent.to_path_buf())?;

        let mut add = Command::from(CommandSpec(&env, "git", &spec.request.root));
        add.args(["worktree", "add"]).arg(&destination).args([
            "-b",
            &branch,
            &spec.request.base_ref,
        ]);
        let output = add.output()?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!("git worktree add failed: {}", stderr.trim()).into());
        }

        let canonical = destination.canonicalize()?;
        let _ = InstalledPrePushHook::try_from((canonical.as_path(), &env))?;

        let mut head_cmd = Command::from(CommandSpec(&env, "git", &canonical));
        head_cmd.args(["rev-parse", "--short=9", "HEAD"]);
        let head = head_cmd
            .output()
            .ok()
            .filter(|out| out.status.success())
            .and_then(|out| String::from_utf8(out.stdout).ok())
            .map(|text| text.trim().to_owned())
            .unwrap_or_default();

        Ok(Self {
            path: canonical,
            branch,
            head,
        })
    }
}

fn create(
    requests: Query<
        '_,
        '_,
        (Entity, &'static WorktreeCreateSpec),
        (Without<WorktreeExecuted>, Without<CliOutcome>),
    >,
    override_home: Query<&WorktreeHome>,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        let home = match override_home.iter().next() {
            Some(configured) => configured.0.clone(),
            None => match EnvVar::from((&Environment::default(), "HOME")).0 {
                Some(path) if !path.is_empty() => PathBuf::from(path),
                _ => {
                    commands
                        .entity(entity)
                        .insert(CliOutcome(Err("Missing HOME environment variable".into())));
                    continue;
                }
            },
        };
        match CreatedWorktreeResult::try_from(CreatedWorktreeSpec { request, home }) {
            Ok(created) => {
                commands.spawn((
                    ManagedWorktree,
                    ChildOf(entity),
                    Order(0),
                    WorktreePath(created.path),
                    BranchName(Some(created.branch)),
                    HeadCommit(created.head),
                    DirtyState::Clean,
                    MergeStatus::Merged,
                    WorktreeLockState {
                        locked: false,
                        current: false,
                        primary: false,
                    },
                ));
                commands.entity(entity).insert(WorktreeExecuted);
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(CliOutcome(Err(error.to_string())));
            }
        }
    }
}

fn clean(
    requests: Query<
        '_,
        '_,
        (Entity, &'static WorktreeCleanSpec),
        (
            With<WorktreeCleanPlanned>,
            Without<WorktreeExecuted>,
            Without<CliOutcome>,
        ),
    >,
    mut worktrees: Query<
        '_,
        '_,
        (
            &'static ChildOf,
            &'static WorktreePath,
            &'static BranchName,
            &'static mut CleanDisposition,
        ),
        With<ManagedWorktree>,
    >,
    mut commands: Commands,
) {
    let env = Environment::default();
    for (request_entity, request) in &requests {
        if request.apply {
            for (parent, path, branch, mut disposition) in &mut worktrees {
                if parent.parent() != request_entity || !disposition.eligible {
                    continue;
                }
                let mut remove = Command::from(CommandSpec(&env, "git", &request.root));
                remove.args(["worktree", "remove"]).arg(&path.0);
                match remove.output() {
                    Ok(output) if output.status.success() => {
                        disposition.removed = true;
                        disposition.reason = "removed".into();
                        if let Some(branch_name) = &branch.0 {
                            let mut del = Command::from(CommandSpec(&env, "git", &request.root));
                            del.args(["branch", "-d", branch_name]);
                            let _ = del.output();
                        }
                    }
                    Ok(output) => {
                        let stderr = String::from_utf8_lossy(&output.stderr);
                        disposition.removed = false;
                        disposition.reason =
                            format!("git worktree remove failed: {}", stderr.trim());
                    }
                    Err(error) => {
                        disposition.removed = false;
                        disposition.reason = format!("git worktree remove failed: {error}");
                    }
                }
            }
        }
        commands.entity(request_entity).insert(WorktreeExecuted);
    }
}

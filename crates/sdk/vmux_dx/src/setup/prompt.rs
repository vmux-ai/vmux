use std::error::Error;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::result;

use super::SetupOnboarding;
use super::worktree::{
    BranchName, CreatedWorktree, ListedWorktrees, ManagedWorktree, WorktreeInspector,
};
use crate::Result;
use crate::environment::{Environment, RequiredEnvVar};
use crate::tui_render::TerminalMode;
use crate::tui_theme::{Theme, ThemeSurface};

const DEFAULT_BRANCH: &str = "my-vmux";

pub(crate) struct OnboardingPrompt<'a> {
    pub(crate) root: &'a Path,
    pub(crate) env: &'a Environment,
    pub(crate) requested_branch: Option<&'a str>,
    pub(crate) mode: TerminalMode,
}

impl TryFrom<&OnboardingPrompt<'_>> for SetupOnboarding {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(prompt: &OnboardingPrompt<'_>) -> Result<Self> {
        let mut stdin = io::stdin().lock();
        let mut stderr = io::stderr().lock();
        Self::try_from((
            prompt,
            &mut stdin as &mut dyn BufRead,
            &mut stderr as &mut dyn Write,
        ))
    }
}

impl TryFrom<(&OnboardingPrompt<'_>, &mut dyn BufRead, &mut dyn Write)> for SetupOnboarding {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (prompt, input, output): (&OnboardingPrompt<'_>, &mut dyn BufRead, &mut dyn Write),
    ) -> Result<Self> {
        let context = WorktreeInspector::from((prompt.root, prompt.env));
        let worktrees = ListedWorktrees::from((prompt.root, prompt.env)).0;
        let theme = Theme::from(prompt.mode);
        writeln!(
            output,
            "\n{}  {}",
            ThemeSurface::Primary(theme, "✦"),
            ThemeSurface::Bold(theme, "Vmux interactive developer setup")
        )?;
        if let Some(branch) = prompt.requested_branch {
            writeln!(
                output,
                "  Using selected worktree: {} ({branch})",
                prompt.root.display()
            )?;
            return Ok(Self {
                interactive: true,
                worktree: prompt.root.to_path_buf(),
                branch: Some(branch.to_owned()),
                created_worktree: false,
                switched_worktree: false,
            });
        }
        let branch_label = context.current_branch.as_deref().unwrap_or("detached HEAD");
        let question = if context.is_linked {
            writeln!(
                output,
                "  Current worktree: {} ({branch_label})",
                prompt.root.display()
            )?;
            "Continue setup in this worktree?"
        } else {
            writeln!(
                output,
                "  Current checkout: {} (primary checkout on {branch_label})",
                prompt.root.display()
            )?;
            writeln!(
                output,
                "  Feature worktrees live under ~/.vmux/worktrees/{}/{}/<name>.",
                context.owner, context.repo
            )?;
            "Create or switch to a feature worktree?"
        };
        let accepted = loop {
            write!(output, "  {question} [Y/n]: ")?;
            output.flush()?;
            let mut line = String::new();
            if input.read_line(&mut line)? == 0 {
                return Err("Setup canceled".into());
            }
            match line.trim().to_ascii_lowercase().as_str() {
                "" | "y" | "yes" => break true,
                "n" | "no" => break false,
                _ => writeln!(output, "  Please enter y or n.")?,
            }
        };
        if context.is_linked == accepted {
            return Ok(Self {
                interactive: true,
                worktree: prompt.root.to_path_buf(),
                branch: context.current_branch,
                created_worktree: false,
                switched_worktree: false,
            });
        }
        WorktreeSelector::try_from((
            prompt,
            context.owner.as_str(),
            context.repo.as_str(),
            worktrees.as_slice(),
            input,
            output,
        ))
        .map(|selected| selected.0)
    }
}

struct WorktreeSelector(SetupOnboarding);

impl
    TryFrom<(
        &OnboardingPrompt<'_>,
        &str,
        &str,
        &[(Option<String>, PathBuf)],
        &mut dyn BufRead,
        &mut dyn Write,
    )> for WorktreeSelector
{
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (prompt, owner, repo, worktrees, input, output): (
            &OnboardingPrompt<'_>,
            &str,
            &str,
            &[(Option<String>, PathBuf)],
            &mut dyn BufRead,
            &mut dyn Write,
        ),
    ) -> Result<Self> {
        let home = PathBuf::from(RequiredEnvVar::try_from((&prompt.env, "HOME")).map(|v| v.0)?);
        loop {
            let branch = loop {
                write!(output, "  Branch name [{DEFAULT_BRANCH}]: ")?;
                output.flush()?;
                let mut line = String::new();
                if input.read_line(&mut line)? == 0 {
                    return Err("Setup canceled".into());
                }
                let raw = line.trim();
                let candidate = if raw.is_empty() { DEFAULT_BRANCH } else { raw };
                match BranchName::try_from(candidate) {
                    Ok(BranchName(valid)) => break valid,
                    Err(message) => writeln!(output, "  {message}")?,
                }
            };
            if let Some((_, existing_path)) = worktrees
                .iter()
                .find(|(existing_branch, _)| existing_branch.as_deref() == Some(branch.as_str()))
            {
                let canonical = existing_path
                    .canonicalize()
                    .unwrap_or_else(|_| existing_path.clone());
                let switched = canonical != prompt.root;
                writeln!(
                    output,
                    "  Using existing worktree: {} ({branch})",
                    canonical.display()
                )?;
                return Ok(Self(SetupOnboarding {
                    interactive: true,
                    worktree: canonical,
                    branch: Some(branch),
                    created_worktree: false,
                    switched_worktree: switched,
                }));
            }
            let destination = PathBuf::from(ManagedWorktree {
                home: &home,
                owner,
                repo,
                branch: &branch,
            });
            if destination.exists() {
                writeln!(
                    output,
                    "  Directory already exists: {}; choose another branch name.",
                    destination.display()
                )?;
                continue;
            }
            let created = CreatedWorktree::try_from((
                prompt.root,
                prompt.env,
                destination.as_path(),
                branch.as_str(),
            ))?
            .0;
            writeln!(
                output,
                "  Created worktree: {} (branch {branch})",
                created.display()
            )?;
            return Ok(Self(SetupOnboarding {
                interactive: true,
                worktree: created,
                branch: Some(branch),
                created_worktree: true,
                switched_worktree: true,
            }));
        }
    }
}

pub(crate) struct HealthSummary<'a> {
    pub(crate) platform: &'a str,
    pub(crate) profile: &'a str,
    pub(crate) worktree: &'a Path,
    pub(crate) branch: Option<&'a str>,
    pub(crate) switched: bool,
    pub(crate) checks: &'a [(String, result::Result<String, String>)],
    pub(crate) hook_installed: bool,
    pub(crate) output: &'a mut dyn Write,
}

impl TryFrom<HealthSummary<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(summary: HealthSummary<'_>) -> Result<Self> {
        let mut missing_required = false;
        for (name, status) in summary.checks {
            let required = matches!(name.as_str(), "cargo" | "rustup")
                || if summary.platform == "desktop" {
                    matches!(name.as_str(), "cargo-packager" | "CEF")
                        || name.ends_with("_bundle_app")
                } else {
                    name == "dx"
                };
            match status {
                Ok(detail) => writeln!(summary.output, "  [ok] {name}: {detail}")?,
                Err(error) if required => {
                    writeln!(summary.output, "  [missing] {name}: {error}")?;
                    missing_required = true;
                }
                Err(_) => {
                    writeln!(
                        summary.output,
                        "  [optional] {name}: not installed (not required for {})",
                        summary.platform
                    )?;
                }
            }
        }
        if summary.hook_installed {
            writeln!(summary.output, "  [ok] pre-push hook: installed")?;
        } else {
            writeln!(summary.output, "  [missing] pre-push hook: not installed")?;
            missing_required = true;
        }
        if missing_required {
            return Err("Development tools are incomplete".into());
        }
        let branch_arg = summary
            .branch
            .filter(|value| !value.is_empty())
            .map(|value| format!(" {value}"))
            .unwrap_or_default();
        let profile_arg = if summary.profile == "dev" {
            String::new()
        } else {
            format!(" -p {}", summary.profile)
        };
        let action = if summary.platform == "desktop" {
            format!("vmux build{branch_arg}{profile_arg} && vmux desktop{branch_arg}{profile_arg}")
        } else {
            format!(
                "vmux build -P {}{branch_arg}{profile_arg} && vmux run -P {}{branch_arg}{profile_arg}",
                summary.platform, summary.platform
            )
        };
        let next = if summary.switched {
            let text = summary.worktree.display().to_string();
            let escaped = if text
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '/' | '.' | '_' | '-' | '~'))
            {
                text
            } else {
                format!("'{}'", text.replace('\'', "'\\''"))
            };
            format!("cd {escaped} && {action}")
        } else {
            action
        };
        writeln!(summary.output, "\nSetup summary:")?;
        writeln!(summary.output, "  worktree: {}", summary.worktree.display())?;
        if let Some(branch) = summary.branch {
            writeln!(summary.output, "  branch:   {branch}")?;
        }
        writeln!(summary.output, "  next:     {next}")?;
        summary.output.flush()?;
        Ok(())
    }
}

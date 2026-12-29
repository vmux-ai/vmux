use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::result;

use super::SetupOnboarding;
use super::worktree::{BranchName, ManagedWorktree, WorktreeInspector};
use crate::Result;
use crate::environment::Environment;
use crate::tui_render::TerminalMode;

const DEFAULT_BRANCH: &str = "my-vmux";

pub(crate) struct OnboardingPrompt<'a> {
    pub(crate) root: &'a Path,
    pub(crate) env: &'a Environment,
    pub(crate) requested_branch: Option<&'a str>,
    pub(crate) mode: TerminalMode,
}

impl OnboardingPrompt<'_> {
    pub(crate) fn run_terminal(&self) -> Result<SetupOnboarding> {
        let mut stdin = io::stdin().lock();
        let mut stderr = io::stderr().lock();
        self.run_with_io(&mut stdin, &mut stderr)
    }

    pub(crate) fn run_with_io<R: BufRead, W: Write>(
        &self,
        input: &mut R,
        output: &mut W,
    ) -> Result<SetupOnboarding> {
        let inspector = WorktreeInspector {
            root: self.root,
            env: self.env,
        };
        let (is_linked, current_branch, owner, repo) = inspector.inspect_context();
        let worktrees = inspector.list_worktrees();
        let theme = crate::tui_render::TerminalModeOps(self.mode).theme();
        writeln!(
            output,
            "\n{}  {}",
            theme.primary("✦"),
            theme.bold("Vmux interactive developer setup")
        )?;
        if let Some(branch) = self.requested_branch {
            writeln!(
                output,
                "  Using selected worktree: {} ({branch})",
                self.root.display()
            )?;
            return Ok(SetupOnboarding {
                interactive: true,
                worktree: self.root.to_path_buf(),
                branch: Some(branch.to_owned()),
                created_worktree: false,
                switched_worktree: false,
            });
        }
        let branch_label = current_branch.as_deref().unwrap_or("detached HEAD");
        if is_linked {
            writeln!(
                output,
                "  Current worktree: {} ({branch_label})",
                self.root.display()
            )?;
            if PromptReader(input).yes_no(output, "Continue setup in this worktree?", true)? {
                return Ok(SetupOnboarding {
                    interactive: true,
                    worktree: self.root.to_path_buf(),
                    branch: current_branch,
                    created_worktree: false,
                    switched_worktree: false,
                });
            }
        } else {
            writeln!(
                output,
                "  Current checkout: {} (primary checkout on {branch_label})",
                self.root.display()
            )?;
            writeln!(
                output,
                "  Feature worktrees live under ~/.vmux/worktrees/{owner}/{repo}/<name>."
            )?;
            if !PromptReader(input).yes_no(
                output,
                "Create or switch to a feature worktree?",
                true,
            )? {
                return Ok(SetupOnboarding {
                    interactive: true,
                    worktree: self.root.to_path_buf(),
                    branch: current_branch,
                    created_worktree: false,
                    switched_worktree: false,
                });
            }
        }
        WorktreeSelector {
            root: self.root,
            env: self.env,
            owner: &owner,
            repo: &repo,
            worktrees: &worktrees,
        }
        .select_or_create(&inspector, input, output)
    }
}

struct WorktreeSelector<'a> {
    root: &'a Path,
    env: &'a Environment,
    owner: &'a str,
    repo: &'a str,
    worktrees: &'a [(Option<String>, PathBuf)],
}

impl WorktreeSelector<'_> {
    fn select_or_create<R: BufRead, W: Write>(
        &self,
        inspector: &WorktreeInspector<'_>,
        input: &mut R,
        output: &mut W,
    ) -> Result<SetupOnboarding> {
        let home = PathBuf::from(self.env.required("HOME")?);
        loop {
            let branch = PromptReader(input).branch(output, DEFAULT_BRANCH)?;
            if let Some((_, existing_path)) = self
                .worktrees
                .iter()
                .find(|(existing_branch, _)| existing_branch.as_deref() == Some(branch.as_str()))
            {
                let canonical = existing_path
                    .canonicalize()
                    .unwrap_or_else(|_| existing_path.clone());
                let switched = canonical != self.root;
                writeln!(
                    output,
                    "  Using existing worktree: {} ({branch})",
                    canonical.display()
                )?;
                return Ok(SetupOnboarding {
                    interactive: true,
                    worktree: canonical,
                    branch: Some(branch),
                    created_worktree: false,
                    switched_worktree: switched,
                });
            }
            let destination = PathBuf::from(ManagedWorktree {
                home: &home,
                owner: self.owner,
                repo: self.repo,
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
            let created = inspector.create(&destination, &branch)?;
            writeln!(
                output,
                "  Created worktree: {} (branch {branch})",
                created.display()
            )?;
            return Ok(SetupOnboarding {
                interactive: true,
                worktree: created,
                branch: Some(branch),
                created_worktree: true,
                switched_worktree: true,
            });
        }
    }
}

struct PromptReader<'a, R>(&'a mut R);

impl<R: BufRead> PromptReader<'_, R> {
    fn yes_no<W: Write>(self, output: &mut W, question: &str, default: bool) -> Result<bool> {
        let hint = if default { "[Y/n]" } else { "[y/N]" };
        loop {
            write!(output, "  {question} {hint}: ")?;
            output.flush()?;
            let mut line = String::new();
            if self.0.read_line(&mut line)? == 0 {
                return Err("Setup canceled".into());
            }
            match line.trim().to_ascii_lowercase().as_str() {
                "" => return Ok(default),
                "y" | "yes" => return Ok(true),
                "n" | "no" => return Ok(false),
                _ => writeln!(output, "  Please enter y or n.")?,
            }
        }
    }

    fn branch<W: Write>(self, output: &mut W, default: &str) -> Result<String> {
        loop {
            write!(output, "  Branch name [{default}]: ")?;
            output.flush()?;
            let mut line = String::new();
            if self.0.read_line(&mut line)? == 0 {
                return Err("Setup canceled".into());
            }
            let raw = line.trim();
            let candidate = if raw.is_empty() { default } else { raw };
            match BranchName::try_from(candidate) {
                Ok(BranchName(valid)) => return Ok(valid),
                Err(message) => writeln!(output, "  {message}")?,
            }
        }
    }
}

pub(crate) struct HealthSummary<'a> {
    pub(crate) platform: &'a str,
    pub(crate) profile: &'a str,
    pub(crate) worktree: &'a Path,
    pub(crate) branch: Option<&'a str>,
    pub(crate) switched: bool,
}

impl HealthSummary<'_> {
    pub(crate) fn next_command(&self) -> String {
        let branch_arg = self
            .branch
            .filter(|value| !value.is_empty())
            .map(|value| format!(" {value}"))
            .unwrap_or_default();
        let profile_arg = if self.profile == "dev" {
            String::new()
        } else {
            format!(" -p {}", self.profile)
        };
        let action = if self.platform == "desktop" {
            format!("vmux build{branch_arg}{profile_arg} && vmux desktop{branch_arg}{profile_arg}")
        } else {
            format!(
                "vmux build -P {}{branch_arg}{profile_arg} && vmux run -P {}{branch_arg}{profile_arg}",
                self.platform, self.platform
            )
        };
        if self.switched {
            let text = self.worktree.display().to_string();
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
        }
    }

    pub(crate) fn verify_environment(
        &self,
        checks: &[(String, result::Result<String, String>)],
        hook_installed: bool,
    ) -> Result<()> {
        let mut stdout = io::stdout().lock();
        self.render_health_summary(checks, hook_installed, &mut stdout)
    }

    pub(crate) fn render_health_summary<W: Write>(
        &self,
        checks: &[(String, result::Result<String, String>)],
        hook_installed: bool,
        output: &mut W,
    ) -> Result<()> {
        let mut missing_required = false;
        for (name, status) in checks {
            let required = crate::setup::RequiredSetupTool::from((self.platform, name.as_str())).0;
            match status {
                Ok(detail) => writeln!(output, "  [ok] {name}: {detail}")?,
                Err(error) if required => {
                    writeln!(output, "  [missing] {name}: {error}")?;
                    missing_required = true;
                }
                Err(_) => {
                    writeln!(
                        output,
                        "  [optional] {name}: not installed (not required for {})",
                        self.platform
                    )?;
                }
            }
        }
        if hook_installed {
            writeln!(output, "  [ok] pre-push hook: installed")?;
        } else {
            writeln!(output, "  [missing] pre-push hook: not installed")?;
            missing_required = true;
        }
        if missing_required {
            return Err("Development tools are incomplete".into());
        }
        let next = self.next_command();
        writeln!(output, "\nSetup summary:")?;
        writeln!(output, "  worktree: {}", self.worktree.display())?;
        if let Some(branch) = self.branch {
            writeln!(output, "  branch:   {branch}")?;
        }
        writeln!(output, "  next:     {next}")?;
        output.flush()?;
        Ok(())
    }
}

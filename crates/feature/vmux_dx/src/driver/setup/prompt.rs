use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

use super::worktree::SetupWorktree;
use crate::Result;
use crate::environment::Environment;
use crate::repository::Checkout;
use crate::setup::SetupOnboarding;
use crate::tui_render::TerminalMode;

const DEFAULT_BRANCH: &str = "my-vmux";

pub(crate) struct SetupPrompt;

impl SetupPrompt {
    pub(crate) fn run_terminal(
        checkout: &Checkout,
        env: &Environment,
        requested_branch: Option<&str>,
        mode: TerminalMode,
    ) -> Result<SetupOnboarding> {
        let mut stdin = io::stdin().lock();
        let mut stderr = io::stderr().lock();
        Self::run_with_io(
            checkout,
            env,
            requested_branch,
            mode,
            &mut stdin,
            &mut stderr,
        )
    }

    pub(crate) fn run_with_io<R: BufRead, W: Write>(
        checkout: &Checkout,
        env: &Environment,
        requested_branch: Option<&str>,
        mode: TerminalMode,
        input: &mut R,
        output: &mut W,
    ) -> Result<SetupOnboarding> {
        let (is_linked, current_branch, owner, repo) =
            SetupWorktree::inspect_context(&checkout.root, env);
        let worktrees = SetupWorktree::list_worktrees(&checkout.root, env);
        let theme = mode.theme();
        writeln!(
            output,
            "\n{}  {}",
            theme.primary("✦"),
            theme.bold("Vmux interactive developer setup")
        )?;
        if let Some(branch) = requested_branch {
            writeln!(
                output,
                "  Using selected worktree: {} ({branch})",
                checkout.root.display()
            )?;
            return Ok(SetupOnboarding {
                interactive: true,
                worktree: checkout.root.clone(),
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
                checkout.root.display()
            )?;
            if Self::prompt_yes_no(input, output, "Continue setup in this worktree?", true)? {
                return Ok(SetupOnboarding {
                    interactive: true,
                    worktree: checkout.root.clone(),
                    branch: current_branch,
                    created_worktree: false,
                    switched_worktree: false,
                });
            }
        } else {
            writeln!(
                output,
                "  Current checkout: {} (primary checkout on {branch_label})",
                checkout.root.display()
            )?;
            writeln!(
                output,
                "  Feature worktrees live under ~/.vmux/worktrees/{owner}/{repo}/<name>."
            )?;
            if !Self::prompt_yes_no(
                input,
                output,
                "Create or switch to a feature worktree?",
                true,
            )? {
                return Ok(SetupOnboarding {
                    interactive: true,
                    worktree: checkout.root.clone(),
                    branch: current_branch,
                    created_worktree: false,
                    switched_worktree: false,
                });
            }
        }
        Self::select_or_create_worktree(checkout, env, (&owner, &repo), &worktrees, input, output)
    }

    fn select_or_create_worktree<R: BufRead, W: Write>(
        checkout: &Checkout,
        env: &Environment,
        slug: (&str, &str),
        worktrees: &[(Option<String>, PathBuf)],
        input: &mut R,
        output: &mut W,
    ) -> Result<SetupOnboarding> {
        let (owner, repo) = slug;
        let home = PathBuf::from(env.required("HOME")?);
        loop {
            let branch = Self::prompt_branch(input, output, DEFAULT_BRANCH)?;
            if let Some((_, existing_path)) = worktrees
                .iter()
                .find(|(existing_branch, _)| existing_branch.as_deref() == Some(branch.as_str()))
            {
                let canonical = existing_path
                    .canonicalize()
                    .unwrap_or_else(|_| existing_path.clone());
                let switched = canonical != checkout.root;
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
            let destination = SetupWorktree::worktree_path(&home, owner, repo, &branch);
            if destination.exists() {
                writeln!(
                    output,
                    "  Directory already exists: {}; choose another branch name.",
                    destination.display()
                )?;
                continue;
            }
            let created = SetupWorktree::create(&checkout.root, env, &destination, &branch)?;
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

    fn prompt_yes_no<R: BufRead, W: Write>(
        input: &mut R,
        output: &mut W,
        question: &str,
        default: bool,
    ) -> Result<bool> {
        let hint = if default { "[Y/n]" } else { "[y/N]" };
        loop {
            write!(output, "  {question} {hint}: ")?;
            output.flush()?;
            let mut line = String::new();
            if input.read_line(&mut line)? == 0 {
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

    fn prompt_branch<R: BufRead, W: Write>(
        input: &mut R,
        output: &mut W,
        default: &str,
    ) -> Result<String> {
        loop {
            write!(output, "  Branch name [{default}]: ")?;
            output.flush()?;
            let mut line = String::new();
            if input.read_line(&mut line)? == 0 {
                return Err("Setup canceled".into());
            }
            let raw = line.trim();
            let candidate = if raw.is_empty() { default } else { raw };
            match SetupWorktree::validate_branch_name(candidate) {
                Ok(valid) => return Ok(valid),
                Err(message) => writeln!(output, "  {message}")?,
            }
        }
    }

    pub(crate) fn next_command(
        platform: &str,
        profile: &str,
        worktree: &Path,
        branch: Option<&str>,
        switched: bool,
    ) -> String {
        let branch_arg = branch
            .filter(|value| !value.is_empty())
            .map(|value| format!(" {value}"))
            .unwrap_or_default();
        let profile_arg = if profile == "dev" {
            String::new()
        } else {
            format!(" -p {profile}")
        };
        let action = if platform == "desktop" {
            format!("vmux build{branch_arg}{profile_arg} && vmux desktop{branch_arg}{profile_arg}")
        } else {
            format!(
                "vmux build -P {platform}{branch_arg}{profile_arg} && vmux run -P {platform}{branch_arg}{profile_arg}"
            )
        };
        if switched {
            format!("cd {} && {action}", Self::format_shell_path(worktree))
        } else {
            action
        }
    }

    fn format_shell_path(path: &Path) -> String {
        let text = path.display().to_string();
        if text
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '/' | '.' | '_' | '-' | '~'))
        {
            text
        } else {
            format!("'{}'", text.replace('\'', "'\\''"))
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn verify_environment(
        platform: &str,
        profile: &str,
        worktree: &Path,
        branch: Option<&str>,
        switched: bool,
        checks: &[(String, std::result::Result<String, String>)],
        hook_installed: bool,
    ) -> Result<()> {
        let mut stdout = io::stdout().lock();
        Self::render_health_summary(
            platform,
            profile,
            worktree,
            branch,
            switched,
            checks,
            hook_installed,
            &mut stdout,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_health_summary<W: Write>(
        platform: &str,
        profile: &str,
        worktree: &Path,
        branch: Option<&str>,
        switched: bool,
        checks: &[(String, std::result::Result<String, String>)],
        hook_installed: bool,
        output: &mut W,
    ) -> Result<()> {
        let mut missing_required = false;
        for (name, status) in checks {
            let required = Self::is_required_tool(platform, name);
            match status {
                Ok(detail) => writeln!(output, "  [ok] {name}: {detail}")?,
                Err(error) if required => {
                    writeln!(output, "  [missing] {name}: {error}")?;
                    missing_required = true;
                }
                Err(_) => {
                    writeln!(
                        output,
                        "  [optional] {name}: not installed (not required for {platform})"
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
        let next = Self::next_command(platform, profile, worktree, branch, switched);
        writeln!(output, "\nSetup summary:")?;
        writeln!(output, "  worktree: {}", worktree.display())?;
        if let Some(branch) = branch {
            writeln!(output, "  branch:   {branch}")?;
        }
        writeln!(output, "  next:     {next}")?;
        output.flush()?;
        Ok(())
    }

    fn is_required_tool(platform: &str, name: &str) -> bool {
        if matches!(name, "cargo" | "rustup") {
            return true;
        }
        if platform == "desktop" {
            matches!(name, "cargo-packager" | "bevy_cef_bundle_app" | "CEF")
        } else {
            name == "dx"
        }
    }
}

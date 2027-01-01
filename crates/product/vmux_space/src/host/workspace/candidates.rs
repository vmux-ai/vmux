use std::path::{Path, PathBuf};

use vmux_git::worktree::{CheckoutInfo, LinkedCheckout, WorktreeRegistration};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(in crate::host) struct ExistingWorktreeCandidate {
    pub(in crate::host) checkout_dir: PathBuf,
    pub(in crate::host) execution_dir: PathBuf,
    pub(in crate::host) branch: String,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(in crate::host) struct ExistingWorktreeCandidates(pub(super) Vec<ExistingWorktreeCandidate>);

impl TryFrom<&Path> for ExistingWorktreeCandidates {
    type Error = String;

    fn try_from(project_dir: &Path) -> Result<Self, Self::Error> {
        let project_dir = project_dir
            .canonicalize()
            .map_err(|error| format!("invalid project directory: {error}"))?;
        let project_checkout =
            CheckoutInfo::try_from(project_dir.as_path()).map_err(|error| error.0)?;
        let relative_dir = project_dir
            .strip_prefix(&project_checkout.root)
            .map_err(|_| "project directory is outside its checkout".to_string())?;
        let mut candidates = Vec::<WorktreeRegistration>::try_from(&project_checkout)
            .map_err(|error| error.0)?
            .into_iter()
            .filter_map(|registration| {
                let branch = registration.branch?;
                let checkout = CheckoutInfo::try_from(registration.path.as_path()).ok()?;
                if checkout.common_dir != project_checkout.common_dir
                    || !LinkedCheckout::from(checkout.root.as_path()).0
                {
                    return None;
                }
                let canonical_root = checkout.root.canonicalize().ok()?;
                let execution_dir = checkout.root.join(relative_dir).canonicalize().ok()?;
                (execution_dir.is_dir() && execution_dir.starts_with(&canonical_root)).then_some(
                    ExistingWorktreeCandidate {
                        checkout_dir: checkout.root,
                        execution_dir,
                        branch,
                    },
                )
            })
            .collect::<Vec<_>>();
        candidates.sort_by(|left, right| left.execution_dir.cmp(&right.execution_dir));
        candidates.dedup_by(|left, right| left.execution_dir == right.execution_dir);
        Ok(Self(candidates))
    }
}

impl TryFrom<(&Path, &Path)> for ExistingWorktreeCandidate {
    type Error = String;

    fn try_from((project_dir, requested): (&Path, &Path)) -> Result<Self, Self::Error> {
        let requested = requested
            .canonicalize()
            .map_err(|error| format!("invalid worktree path: {error}"))?;
        ExistingWorktreeCandidates::try_from(project_dir)?
            .0
            .into_iter()
            .find(|candidate| {
                requested == candidate.execution_dir
                    || requested.starts_with(&candidate.execution_dir)
                    || requested == candidate.checkout_dir
                    || requested.starts_with(&candidate.checkout_dir)
            })
            .ok_or_else(|| {
                format!(
                    "{} is not an existing linked worktree for this repository",
                    requested.display()
                )
            })
    }
}

impl TryFrom<ExistingWorktreeCandidates> for Option<ExistingWorktreeCandidate> {
    type Error = String;

    fn try_from(mut candidates: ExistingWorktreeCandidates) -> Result<Self, Self::Error> {
        match candidates.0.len() {
            0 => Ok(None),
            1 => Ok(candidates.0.pop()),
            _ => {
                let existing = candidates
                    .0
                    .iter()
                    .enumerate()
                    .map(|(index, candidate)| {
                        format!(
                            "{}. {} — {}",
                            index + 2,
                            candidate.branch,
                            candidate.execution_dir.display()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                Err(format!(
                    "Multiple existing worktrees match this repository. Ask the user with request_user_choice using these options, then call create_worktree again with create=true or the selected path:\n1. Create new worktree\n{existing}"
                ))
            }
        }
    }
}

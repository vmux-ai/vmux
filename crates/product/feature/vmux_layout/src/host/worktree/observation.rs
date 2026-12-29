use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::CascadeRemovePlugin;
use vmux_git::worktree::CheckoutInfo;
use vmux_git::worktree::fingerprint::CheckoutFingerprint;

use super::reconcile::ReconcileFinishSet;
use super::{
    TabDirectoryObservationKind, TabDirectoryObserved, TabDirectoryRebindSet, TabWorktreeReady,
};
use crate::tab::{Tab, TabWorkspace, TabWorktree, TabWorktreeUnavailable};

pub(super) struct ObservationPlugin;

impl Plugin for ObservationPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(CascadeRemovePlugin::<Tab, CheckoutObservation>::default())
            .add_message::<TabDirectoryObserved>()
            .configure_sets(
                Update,
                TabDirectoryRebindSet.in_set(vmux_ecs::LayoutSet::TabDirectoryRebind),
            )
            .add_systems(
                Update,
                rebind_directories
                    .in_set(TabDirectoryRebindSet)
                    .after(ReconcileFinishSet),
            );
    }
}

#[derive(Component, Default)]
pub(crate) struct CheckoutObservation(pub(super) Option<CheckoutIdentity>);

#[derive(Clone)]
pub(super) struct CheckoutIdentity {
    startup_dir: String,
    info: CheckoutInfo,
    fingerprint: CheckoutFingerprint,
}

impl TryFrom<(String, &CheckoutInfo)> for CheckoutIdentity {
    type Error = ();

    fn try_from((startup_dir, info): (String, &CheckoutInfo)) -> Result<Self, Self::Error> {
        Ok(Self {
            startup_dir,
            info: info.clone(),
            fingerprint: CheckoutFingerprint::read(info).ok_or(())?,
        })
    }
}

impl CheckoutIdentity {
    pub(super) fn observed_directory(path: &Path) -> Option<PathBuf> {
        if !path.is_absolute() || !path.exists() {
            return None;
        }
        let start = if path.is_dir() { path } else { path.parent()? };
        start.canonicalize().ok()
    }
}

fn rebind_directories(
    mut reader: PopulatedMessageReader<TabDirectoryObserved>,
    mut tabs: Query<&mut Tab>,
    mut workspaces: Query<&mut TabWorkspace>,
    managed: Query<(), With<TabWorktree>>,
    mut observations: Query<&mut CheckoutObservation>,
    mut commands: Commands,
) {
    let is_within = |dir: &Path, root: &Path| {
        dir.starts_with(root)
            && !dir
                .ancestors()
                .take_while(|ancestor| *ancestor != root)
                .any(|ancestor| ancestor.join(".git").exists())
    };
    for observed in reader.read() {
        let (Some(observed_dir), Ok(mut tab)) = (
            CheckoutIdentity::observed_directory(&observed.path),
            tabs.get_mut(observed.tab),
        ) else {
            continue;
        };
        let Some(current) = tab.startup_dir.clone() else {
            continue;
        };
        let Ok(current_dir) = Path::new(&current).canonicalize() else {
            continue;
        };
        if is_within(&observed_dir, &current_dir) {
            continue;
        }
        let Ok(observed_info) = CheckoutInfo::try_from(observed_dir.as_path()) else {
            continue;
        };
        let cached = observations
            .get(observed.tab)
            .ok()
            .and_then(|obs| obs.0.as_ref())
            .filter(|obs| {
                obs.startup_dir == current
                    && CheckoutFingerprint::read(&obs.info).as_ref() == Some(&obs.fingerprint)
            })
            .map(|obs| obs.info.clone());
        let current_info = match cached {
            Some(info) => Some(info),
            None => {
                let info = CheckoutInfo::try_from(Path::new(&current)).ok();
                let next = info
                    .as_ref()
                    .and_then(|info| CheckoutIdentity::try_from((current, info)).ok());
                if let Ok(mut obs) = observations.get_mut(observed.tab) {
                    obs.0 = next;
                } else {
                    commands
                        .entity(observed.tab)
                        .insert(CheckoutObservation(next));
                }
                info
            }
        };
        let in_current = match current_info.as_ref() {
            Some(info) => is_within(&observed_dir, &info.root) || info.root == observed_info.root,
            None => current_dir.ancestors().any(|a| a.join(".git").exists()),
        };
        let same_repository = current_info
            .as_ref()
            .is_some_and(|info| info.common_dir == observed_info.common_dir);
        if in_current || (!same_repository && observed.kind != TabDirectoryObservationKind::Edit) {
            continue;
        }
        let Some(startup_dir) = observed_info.root.to_str().map(str::to_owned) else {
            continue;
        };
        if !same_repository {
            if let Ok(mut workspace) = workspaces.get_mut(observed.tab) {
                workspace.project_dir.clone_from(&startup_dir);
            } else {
                commands.entity(observed.tab).insert(TabWorkspace {
                    project_dir: startup_dir.clone(),
                });
            }
        }
        tab.startup_dir = Some(startup_dir.clone());
        let next = CheckoutIdentity::try_from((startup_dir, &observed_info)).ok();
        if let Ok(mut obs) = observations.get_mut(observed.tab) {
            obs.0 = next;
        } else {
            commands
                .entity(observed.tab)
                .insert(CheckoutObservation(next));
        }
        if managed.contains(observed.tab) {
            commands
                .entity(observed.tab)
                .remove::<(TabWorktree, TabWorktreeReady, TabWorktreeUnavailable)>();
        }
    }
}

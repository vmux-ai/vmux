use std::path::{Path, PathBuf};

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_git::worktree::CheckoutInfo;

use super::reconcile::ReconcileFinishSet;
use super::{TabDirectoryRebindSet, TabWorktreeReady};
use crate::platform::fingerprint::CheckoutFingerprint;
use crate::tab::{Tab, TabWorkspace, TabWorktree, TabWorktreeUnavailable};

pub(super) struct ObservationPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct ObservationRetireSet;

impl Plugin for ObservationPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<TabDirectoryObserved>()
            .configure_sets(
                Update,
                TabDirectoryRebindSet.in_set(vmux_ecs::LayoutSet::TabDirectoryRebind),
            )
            .add_systems(Update, retire.in_set(ObservationRetireSet))
            .add_systems(
                Update,
                rebind_directories
                    .in_set(TabDirectoryRebindSet)
                    .after(ReconcileFinishSet),
            );
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabDirectoryObservationKind {
    Read,
    Edit,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct TabDirectoryObserved {
    pub tab: Entity,
    pub path: PathBuf,
    pub kind: TabDirectoryObservationKind,
}

#[derive(Component, Default)]
pub(crate) struct CheckoutObservation(pub(super) Option<CheckoutIdentity>);

#[derive(Clone)]
pub(super) struct CheckoutIdentity {
    startup_dir: String,
    info: CheckoutInfo,
    fingerprint: CheckoutFingerprint,
}

#[derive(SystemParam)]
pub(super) struct CheckoutObservations<'w, 's> {
    values: Query<'w, 's, &'static mut CheckoutObservation>,
    commands: Commands<'w, 's>,
}

impl CheckoutIdentity {
    fn new(startup_dir: String, info: &CheckoutInfo) -> Option<Self> {
        Some(Self {
            startup_dir,
            info: info.clone(),
            fingerprint: CheckoutFingerprint::read(info)?,
        })
    }

    fn is_current(&self, startup_dir: &str) -> bool {
        self.startup_dir == startup_dir
            && CheckoutFingerprint::read(&self.info).as_ref() == Some(&self.fingerprint)
    }
}

impl CheckoutObservations<'_, '_> {
    pub(super) fn observed_directory(path: &Path) -> Option<PathBuf> {
        if !path.is_absolute() || !path.exists() {
            return None;
        }
        let start = if path.is_dir() { path } else { path.parent()? };
        start.canonicalize().ok()
    }

    fn is_within(dir: &Path, root: &Path) -> bool {
        dir.starts_with(root)
            && !dir
                .ancestors()
                .take_while(|ancestor| *ancestor != root)
                .any(|ancestor| ancestor.join(".git").exists())
    }

    fn current(&self, tab: Entity, startup_dir: &str) -> Option<CheckoutInfo> {
        let observation = self.values.get(tab).ok()?.0.as_ref()?;
        if !observation.is_current(startup_dir) {
            return None;
        }
        Some(observation.info.clone())
    }

    fn store(&mut self, tab: Entity, startup_dir: String, info: Option<&CheckoutInfo>) {
        let next = info.and_then(|info| CheckoutIdentity::new(startup_dir, info));
        match self.values.get_mut(tab) {
            Ok(mut observation) => observation.0 = next,
            Err(_) => {
                self.commands.entity(tab).insert(CheckoutObservation(next));
            }
        }
    }
}

fn retire(
    mut removed: RemovedComponents<Tab>,
    tabs: Query<(), With<Tab>>,
    mut observations: Query<&mut CheckoutObservation>,
    mut commands: Commands,
) {
    for entity in removed.read() {
        let Ok(mut observation) = observations.get_mut(entity) else {
            continue;
        };
        if tabs.contains(entity) {
            observation.0 = None;
        } else {
            commands.entity(entity).remove::<CheckoutObservation>();
        }
    }
}

fn rebind_directories(
    mut reader: MessageReader<TabDirectoryObserved>,
    mut tabs: Query<&mut Tab>,
    mut workspaces: Query<&mut TabWorkspace>,
    managed: Query<(), With<TabWorktree>>,
    mut checkouts: CheckoutObservations,
    mut commands: Commands,
) {
    for observed in reader.read() {
        let Some(observed_dir) = CheckoutObservations::observed_directory(&observed.path) else {
            continue;
        };
        let Ok(mut tab) = tabs.get_mut(observed.tab) else {
            continue;
        };
        let Some(current) = tab.startup_dir.clone() else {
            continue;
        };
        let Ok(current_dir) = Path::new(&current).canonicalize() else {
            continue;
        };
        if CheckoutObservations::is_within(&observed_dir, &current_dir) {
            continue;
        }
        let Ok(observed_info) = CheckoutInfo::try_from(observed_dir.as_path()) else {
            continue;
        };
        let current_info = match checkouts.current(observed.tab, &current) {
            Some(info) => Some(info),
            None => {
                let info = CheckoutInfo::try_from(Path::new(&current)).ok();
                checkouts.store(observed.tab, current, info.as_ref());
                info
            }
        };
        if current_info.is_none()
            && current_dir
                .ancestors()
                .any(|ancestor| ancestor.join(".git").exists())
        {
            continue;
        }
        if current_info.as_ref().is_some_and(|current_info| {
            CheckoutObservations::is_within(&observed_dir, &current_info.root)
        }) {
            continue;
        }
        let should_rebind = match current_info.as_ref() {
            Some(current_info) if current_info.root == observed_info.root => false,
            Some(current_info) if current_info.common_dir == observed_info.common_dir => true,
            Some(_) | None => observed.kind == TabDirectoryObservationKind::Edit,
        };
        if !should_rebind {
            continue;
        }
        let same_repository = current_info
            .as_ref()
            .is_some_and(|current| current.common_dir == observed_info.common_dir);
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
        checkouts.store(observed.tab, startup_dir, Some(&observed_info));
        if managed.contains(observed.tab) {
            commands
                .entity(observed.tab)
                .remove::<TabWorktree>()
                .remove::<TabWorktreeReady>()
                .remove::<TabWorktreeUnavailable>();
        }
    }
}

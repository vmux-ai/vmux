use std::collections::{BTreeMap, HashMap};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
#[cfg(test)]
use vmux_contract::event::ProjectRow;
use vmux_contract::layout::space::{Space, SpaceHierarchy, SpaceId};
use vmux_contract::layout::tab::{Tab, TabWorkspace, TabWorktree};
use vmux_ecs::Cwd;
use vmux_git::worktree::{CheckoutInfo, LinkedRepoRoot};
use vmux_git::{GitTask, Runtime};
use vmux_manifest::command::CommandBarProjectRoots;
use vmux_manifest::settings::SettingsSaveRequest;
use vmux_project::Registered;

use super::super::plugin::SpaceStartupSyncSet;
use crate::settings::{SpaceConfig, SpaceKey, SpaceProject, SpaceProjectRecord};

pub(super) struct ProjectDiscoveryPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct ProjectScanSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct ProjectRememberSet;

impl Plugin for ProjectDiscoveryPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_repository_roots)
            .add_systems(
                Update,
                (
                    remember
                        .before(SpaceStartupSyncSet)
                        .in_set(ProjectRememberSet),
                    start_repo_root_resolutions.after(remember),
                    finish_repo_root_resolutions
                        .after(start_repo_root_resolutions)
                        .in_set(ProjectRememberSet),
                    start_repository_scans.after(remember),
                    finish_repository_scans
                        .after(start_repository_scans)
                        .in_set(ProjectScanSet),
                ),
            );
    }
}

fn spawn_repository_roots(mut commands: Commands) {
    commands.spawn((
        Name::new("Repository roots"),
        RepoRoots::default(),
        CommandBarProjectRoots::default(),
    ));
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub(super) struct ProjectRepositoryFact {
    pub(super) source: PathBuf,
    pub(super) checkout: Option<(PathBuf, PathBuf)>,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct ProjectRepositoryScan {
    source: PathBuf,
    task: GitTask<Option<(PathBuf, PathBuf)>>,
}

pub(super) type RepositoryRoots = BTreeMap<String, (PathBuf, PathBuf)>;

#[cfg(test)]
pub(super) fn read_repository_roots(rows: &[ProjectRow]) -> RepositoryRoots {
    let mut roots = BTreeMap::new();
    for row in rows {
        let path = Path::new(&row.path);
        if let Ok(checkout) = CheckoutInfo::try_from(path) {
            let identity = LinkedRepoRoot::try_from(checkout.root.as_path())
                .ok()
                .map(|root| root.0)
                .unwrap_or_else(|| checkout.root.clone());
            let identity = identity.canonicalize().unwrap_or(identity);
            roots.insert(row.path.clone(), (checkout.root, identity));
        }
    }
    roots
}

fn start_repository_scans(
    projects: Query<
        (Entity, &Cwd, Option<&ProjectRepositoryFact>),
        (With<Registered>, Without<ProjectRepositoryScan>),
    >,
    spaces: Query<
        (Entity, &SpaceId, Option<&ProjectRepositoryFact>),
        (With<Space>, Without<ProjectRepositoryScan>),
    >,
    settings: Query<&SpaceConfig>,
    runtime: Res<Runtime>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let wake = wake.as_deref().map(|wake| wake.0.clone());
    for (entity, cwd, fact) in &projects {
        if cwd.0.as_os_str().is_empty()
            || cwd
                .0
                .components()
                .any(|component| component.as_os_str() == OsStr::new(".git"))
        {
            continue;
        }
        if fact.is_some_and(|fact| fact.source == cwd.0) {
            continue;
        }
        let path = cwd.0.clone();
        let scan_path = path.clone();
        let Some(task) = runtime
            .interactive
            .try_spawn(wake.clone(), move || {
                let checkout = CheckoutInfo::try_from(scan_path.as_path()).ok()?;
                let identity = LinkedRepoRoot::try_from(checkout.root.as_path())
                    .ok()
                    .map(|root| root.0)
                    .unwrap_or_else(|| checkout.root.clone());
                let identity = identity.canonicalize().unwrap_or(identity);
                Some((checkout.root, identity))
            })
            .ok()
        else {
            return;
        };
        commands
            .entity(entity)
            .insert(ProjectRepositoryScan { source: path, task });
    }
    let Some(settings) = settings.iter().next() else {
        return;
    };
    for (entity, space_id, fact) in &spaces {
        let Some(active) = SpaceKey::try_from((&SpaceKey(space_id.0.clone()), &settings.spaces))
            .ok()
            .and_then(|key| settings.spaces.get(&key.0))
            .and_then(Option::<&str>::from)
        else {
            continue;
        };
        let path = PathBuf::from(active);
        if path.as_os_str().is_empty()
            || path
                .components()
                .any(|component| component.as_os_str() == OsStr::new(".git"))
        {
            continue;
        }
        if fact.is_some_and(|fact| fact.source == path) {
            continue;
        }
        let scan_path = path.clone();
        let Some(task) = runtime
            .interactive
            .try_spawn(wake.clone(), move || {
                let checkout = CheckoutInfo::try_from(scan_path.as_path()).ok()?;
                let identity = LinkedRepoRoot::try_from(checkout.root.as_path())
                    .ok()
                    .map(|root| root.0)
                    .unwrap_or_else(|| checkout.root.clone());
                let identity = identity.canonicalize().unwrap_or(identity);
                Some((checkout.root, identity))
            })
            .ok()
        else {
            return;
        };
        commands
            .entity(entity)
            .insert(ProjectRepositoryScan { source: path, task });
    }
}

fn finish_repository_scans(
    mut scans: Populated<(Entity, &mut ProjectRepositoryScan)>,
    mut commands: Commands,
) {
    for (entity, mut scan) in &mut scans {
        let Some(output) = scan.task.poll() else {
            continue;
        };
        commands.entity(entity).remove::<ProjectRepositoryScan>();
        let Ok(checkout) = output else {
            continue;
        };
        commands.entity(entity).insert(ProjectRepositoryFact {
            source: scan.source.clone(),
            checkout,
        });
    }
}

#[derive(Component, Default)]
struct RepoRoots(HashMap<String, Option<String>>);

#[derive(Component, Clone)]
#[relationship(relationship_target = PendingSpaceRepoRoots)]
pub(super) struct PendingRepoRoot {
    #[relationship]
    pub(super) space: Entity,
    pub(super) dir: String,
}

#[derive(Component)]
#[relationship_target(relationship = PendingRepoRoot)]
pub(super) struct PendingSpaceRepoRoots(Vec<Entity>);

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct RepoRootTask(pub(super) GitTask<Option<String>>);

fn remember(
    bound: Populated<(
        Entity,
        Ref<TabWorkspace>,
        Option<Ref<TabWorktree>>,
        Option<&Tab>,
    )>,
    spaces: SpaceHierarchy,
    roots: Single<&RepoRoots>,
    mut config: Query<&mut SpaceConfig>,
    mut saves: MessageWriter<SettingsSaveRequest>,
    mut commands: Commands,
) {
    let Some(mut config) = config.iter_mut().next() else {
        return;
    };
    for (tab_entity, workspace, worktree, tab) in &bound {
        if !workspace.is_changed()
            && !worktree
                .as_ref()
                .is_some_and(|worktree| worktree.is_changed())
        {
            continue;
        }
        let dir = workspace.project_dir.trim();
        if dir.is_empty() {
            continue;
        }
        let Some(space) = spaces.get(tab_entity) else {
            continue;
        };
        let Some(space_id) = spaces.id(space) else {
            continue;
        };
        let project = match worktree.as_ref() {
            Some(worktree) if !worktree.repo_root.trim().is_empty() => {
                commands
                    .entity(tab_entity)
                    .remove::<(PendingRepoRoot, RepoRootTask)>();
                let checkout = tab
                    .and_then(|tab| tab.startup_dir.as_deref())
                    .filter(|path| !path.is_empty())
                    .unwrap_or_else(|| {
                        if worktree.checkout_dir.is_empty() {
                            dir
                        } else {
                            &worktree.checkout_dir
                        }
                    });
                SpaceProject::from((&worktree.repo_root, checkout))
            }
            _ => {
                let Some(root) = roots.0.get(dir).cloned() else {
                    commands
                        .entity(tab_entity)
                        .remove::<RepoRootTask>()
                        .insert(PendingRepoRoot {
                            space,
                            dir: dir.to_string(),
                        });
                    continue;
                };
                match root {
                    Some(root) => SpaceProject::from((&root, dir)),
                    None => SpaceProject::from(dir),
                }
            }
        };
        let record = SpaceProjectRecord { space_id, project };
        if Box::<dyn FnOnce(&mut SpaceConfig) -> bool>::from(record)(
            config.bypass_change_detection(),
        ) {
            config.set_changed();
            saves.write(SettingsSaveRequest);
        }
    }
}

fn start_repo_root_resolutions(
    pending: Query<(Entity, &PendingRepoRoot), Without<RepoRootTask>>,
    runtime: Res<Runtime>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let wake = wake.as_deref().map(|wake| wake.0.clone());
    for (entity, pending) in &pending {
        let dir = pending.dir.clone();
        let Some(task) = runtime
            .interactive
            .try_spawn(wake.clone(), move || {
                let root = LinkedRepoRoot::try_from(Path::new(&dir)).ok()?.0;
                let root = root.to_string_lossy().into_owned();
                (root != dir && !root.is_empty()).then_some(root)
            })
            .ok()
        else {
            break;
        };
        commands.entity(entity).insert(RepoRootTask(task));
    }
}

fn finish_repo_root_resolutions(
    mut tasks: Query<(Entity, Option<&PendingRepoRoot>, &mut RepoRootTask)>,
    workspaces: Query<&TabWorkspace>,
    worktrees: Query<(), With<TabWorktree>>,
    spaces: SpaceHierarchy,
    mut roots: Single<&mut RepoRoots>,
    mut config: Query<&mut SpaceConfig>,
    mut saves: MessageWriter<SettingsSaveRequest>,
    mut commands: Commands,
) {
    let mut config = config.iter_mut().next();
    for (entity, pending, mut task) in &mut tasks {
        let Some(pending) = pending else {
            commands.entity(entity).remove::<RepoRootTask>();
            continue;
        };
        let Some(output) = task.0.poll() else {
            continue;
        };
        let Ok(root) = output else {
            commands.entity(entity).remove::<RepoRootTask>();
            continue;
        };
        roots.0.insert(pending.dir.clone(), root.clone());
        let current = workspaces
            .get(entity)
            .is_ok_and(|workspace| workspace.project_dir.trim() == pending.dir)
            && !worktrees.contains(entity)
            && spaces.get(entity) == Some(pending.space);
        if current
            && let Some(config) = config.as_mut()
            && let Some(space_id) = spaces.id(pending.space)
        {
            let project = match root {
                Some(root) => SpaceProject::from((&root, &pending.dir)),
                None => SpaceProject::from(pending.dir.as_str()),
            };
            let record = SpaceProjectRecord { space_id, project };
            if Box::<dyn FnOnce(&mut SpaceConfig) -> bool>::from(record)(
                config.bypass_change_detection(),
            ) {
                config.set_changed();
                saves.write(SettingsSaveRequest);
            }
        }
        commands
            .entity(entity)
            .remove::<(PendingRepoRoot, RepoRootTask)>();
    }
}

use std::collections::{BTreeMap, HashMap};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::winit::EventLoopProxyWrapper;
use vmux_command::CommandBarProjectRoots;
use vmux_ecs::Cwd;
#[cfg(test)]
use vmux_ecs::event::ProjectRow;
use vmux_git::worktree::{CheckoutInfo, LinkedRepoRoot};
use vmux_git::{GitRuntime, GitTask};
use vmux_layout::space::{EffectiveStartupSet, Space, SpaceHierarchy, SpaceId};
use vmux_layout::tab::{Tab, TabWorkspace, TabWorktree};
use vmux_project::Registered;
use vmux_setting::{AppSettings, SettingsSaveRequest, SpaceProject};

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
                        .before(EffectiveStartupSet)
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
struct ProjectRepositoryScan {
    source: PathBuf,
    task: GitTask<Option<(PathBuf, PathBuf)>>,
}

pub(super) struct RepositoryScan {
    pub(super) roots: BTreeMap<String, (PathBuf, PathBuf)>,
}

impl RepositoryScan {
    fn read_path(path: &Path) -> Option<(PathBuf, PathBuf)> {
        let checkout = CheckoutInfo::try_from(path).ok()?;
        let identity =
            LinkedRepoRoot::find(&checkout.root).unwrap_or_else(|| checkout.root.clone());
        let identity = identity.canonicalize().unwrap_or(identity);
        Some((checkout.root, identity))
    }

    #[cfg(test)]
    pub(super) fn read(rows: &[ProjectRow]) -> Self {
        let mut roots = BTreeMap::new();
        for row in rows {
            if let Some(metadata) = Self::read_path(Path::new(&row.path)) {
                roots.insert(row.path.clone(), metadata);
            }
        }
        Self { roots }
    }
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
    settings: Option<Res<AppSettings>>,
    runtime: Res<GitRuntime>,
    wake: Option<Res<EventLoopProxyWrapper>>,
    mut commands: Commands,
) {
    let wake = wake.as_deref().map(|wake| (**wake).clone());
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
        let Some(task) = runtime.spawn(wake.clone(), move || RepositoryScan::read_path(&scan_path))
        else {
            return;
        };
        commands
            .entity(entity)
            .insert(ProjectRepositoryScan { source: path, task });
    }
    let Some(settings) = settings.as_deref() else {
        return;
    };
    for (entity, space_id, fact) in &spaces {
        let Some(active) = settings
            .space(&space_id.0)
            .and_then(|space| space.active_dir())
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
        let Some(task) = runtime.spawn(wake.clone(), move || RepositoryScan::read_path(&scan_path))
        else {
            return;
        };
        commands
            .entity(entity)
            .insert(ProjectRepositoryScan { source: path, task });
    }
}

fn finish_repository_scans(
    mut scans: Query<(Entity, &mut ProjectRepositoryScan)>,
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

#[derive(SystemParam)]
struct SpaceOfTab<'w, 's> {
    hierarchy: SpaceHierarchy<'w, 's>,
}

impl SpaceOfTab<'_, '_> {
    fn find(&self, tab: Entity) -> Option<String> {
        self.hierarchy.id(tab)
    }
}

#[derive(Component, Default)]
struct RepoRoots(HashMap<String, Option<String>>);

impl RepoRoots {
    fn cached(&self, dir: &str) -> Option<Option<String>> {
        self.0.get(dir).cloned()
    }

    fn remember(&mut self, dir: String, root: Option<String>) {
        self.0.insert(dir, root);
    }

    fn read(dir: &str) -> Option<String> {
        let root = LinkedRepoRoot::find(Path::new(dir))?;
        let root = root.to_string_lossy().into_owned();
        (root != dir && !root.is_empty()).then_some(root)
    }
}

#[derive(Component, Clone)]
pub(super) struct PendingRepoRoot {
    space_id: String,
    dir: String,
}

#[derive(Component)]
pub(super) struct RepoRootTask(GitTask<Option<String>>);

fn remember(
    bound: Query<(
        Entity,
        Ref<TabWorkspace>,
        Option<Ref<TabWorktree>>,
        Option<&Tab>,
    )>,
    space_of_tab: SpaceOfTab,
    roots: Single<&RepoRoots>,
    settings: Option<ResMut<AppSettings>>,
    mut saves: MessageWriter<SettingsSaveRequest>,
    mut commands: Commands,
) {
    if bound.is_empty() {
        return;
    }
    let Some(mut settings) = settings else {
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
        let Some(space_id) = space_of_tab.find(tab_entity) else {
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
                SpaceProject::checked_out(&worktree.repo_root, checkout)
            }
            _ => {
                let Some(root) = roots.cached(dir) else {
                    commands
                        .entity(tab_entity)
                        .remove::<RepoRootTask>()
                        .insert(PendingRepoRoot {
                            space_id,
                            dir: dir.to_string(),
                        });
                    continue;
                };
                match root {
                    Some(root) => SpaceProject::checked_out(&root, dir),
                    None => SpaceProject::at(dir),
                }
            }
        };
        if settings
            .bypass_change_detection()
            .remember_space_project(&space_id, project)
        {
            saves.write(SettingsSaveRequest);
            settings.set_changed();
        }
    }
}

fn start_repo_root_resolutions(
    pending: Query<(Entity, &PendingRepoRoot), Without<RepoRootTask>>,
    runtime: Res<GitRuntime>,
    wake: Option<Res<EventLoopProxyWrapper>>,
    mut commands: Commands,
) {
    let wake = wake.as_deref().map(|wake| (**wake).clone());
    for (entity, pending) in &pending {
        let dir = pending.dir.clone();
        let Some(task) = runtime.spawn(wake.clone(), move || RepoRoots::read(&dir)) else {
            break;
        };
        commands.entity(entity).insert(RepoRootTask(task));
    }
}

fn finish_repo_root_resolutions(
    mut tasks: Query<(Entity, &PendingRepoRoot, &mut RepoRootTask)>,
    workspaces: Query<&TabWorkspace>,
    worktrees: Query<(), With<TabWorktree>>,
    space_of_tab: SpaceOfTab,
    mut roots: Single<&mut RepoRoots>,
    settings: Option<ResMut<AppSettings>>,
    mut saves: MessageWriter<SettingsSaveRequest>,
    mut commands: Commands,
) {
    let mut settings = settings;
    for (entity, pending, mut task) in &mut tasks {
        let Some(output) = task.0.poll() else {
            continue;
        };
        let Ok(root) = output else {
            commands.entity(entity).remove::<RepoRootTask>();
            continue;
        };
        roots.remember(pending.dir.clone(), root.clone());
        let current = workspaces
            .get(entity)
            .is_ok_and(|workspace| workspace.project_dir.trim() == pending.dir)
            && !worktrees.contains(entity)
            && space_of_tab.find(entity).as_deref() == Some(pending.space_id.as_str());
        if current && let Some(settings) = settings.as_mut() {
            let project = match root {
                Some(root) => SpaceProject::checked_out(&root, &pending.dir),
                None => SpaceProject::at(&pending.dir),
            };
            if settings
                .bypass_change_detection()
                .remember_space_project(&pending.space_id, project)
            {
                saves.write(SettingsSaveRequest);
                settings.set_changed();
            }
        }
        commands
            .entity(entity)
            .remove::<(PendingRepoRoot, RepoRootTask)>();
    }
}

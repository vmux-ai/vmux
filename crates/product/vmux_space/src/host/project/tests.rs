use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{fs, sync::mpsc, thread};
use vmux_ecs::time::TimePlugin;

use bevy_ecs::relationship::RelationshipTarget;
use vmux_api::avatar::IdenticonSpec;
use vmux_contract::event::ProjectTreeToggle;
use vmux_contract::layout::pane::Pane;
use vmux_contract::layout::tab::{Tab, TabWorkspace, TabWorktree};
use vmux_ecs::{Active, Cwd, Ready, Revision};
use vmux_git::worktree::{CheckoutInfo, InitCheckout, InitialSnapshot, WorktreeInfo};
use vmux_manifest::command::CommandBarProjectRoots;
use vmux_manifest::settings::SettingsSaveRequest;
use vmux_path::DisplayPath;
use vmux_profile::{ProjectsDirectory, ProjectsRoot};
use vmux_project::{
    PendingProjectArchive, PendingProjectRemoval, PendingProjectSave, Project, ProjectChanged,
    ProjectId, Registered, Repository, Root,
};

use crate::settings::{SpaceConfig, SpaceOverrides, SpaceProject};

use super::catalog::PickerDirectory;
use super::discovery::{PendingRepoRoot, PendingSpaceRepoRoots, ProjectRememberSet, RepoRootTask};
use super::*;

#[derive(Resource, Default)]
struct SawSettingsChange(bool);

fn record_settings_change(settings: Query<Ref<SpaceConfig>>, mut saw: ResMut<SawSettingsChange>) {
    saw.0 = settings.iter().next().is_some_and(|s| s.is_changed());
}

struct Fixture {
    app: App,
    tab: Entity,
    space: Entity,
    pane: Entity,
}

#[cfg(test)]
impl Fixture {
    fn start(space_id: &str) -> Self {
        let mut app = App::new();
        app.add_plugins((TimePlugin, vmux_ecs::OperationPlugin, SpaceProjectPlugin))
            .add_message::<SettingsSaveRequest>()
            .init_resource::<SawSettingsChange>()
            .add_systems(Update, record_settings_change.after(ProjectRememberSet));
        app.world_mut().spawn(SpaceConfig::default());
        let space = app
            .world_mut()
            .spawn((Space, SpaceId(space_id.to_string())))
            .id();
        let tab = app.world_mut().spawn((Tab::default(), ChildOf(space))).id();
        let pane = app.world_mut().spawn((Pane, ChildOf(tab))).id();
        app.update();
        Self {
            app,
            tab,
            space,
            pane,
        }
    }

    fn toggle(&mut self, path: &str, pane_id: String) {
        self.app
            .world_mut()
            .trigger(vmux_ecs::UiEvent::<ProjectTreeToggle> {
                page: Entity::PLACEHOLDER,
                payload: ProjectTreeToggle {
                    path: path.to_string(),
                    pane_id,
                },
            });
        self.app.update();
    }

    fn open_dirs(&self) -> Vec<String> {
        self.app
            .world()
            .get::<ExpandedProjectDirs>(self.space)
            .map(|dirs| dirs.0.clone())
            .unwrap_or_default()
    }

    fn select(&mut self, project_dir: &str) {
        self.app
            .world_mut()
            .entity_mut(self.tab)
            .insert(TabWorkspace {
                project_dir: project_dir.to_string(),
            });
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            self.app.update();
            if self.app.world().get::<PendingRepoRoot>(self.tab).is_none()
                && self.app.world().get::<RepoRootTask>(self.tab).is_none()
            {
                break;
            }
            assert!(Instant::now() < deadline);
            thread::yield_now();
        }
    }

    fn select_worktree(&mut self, project_dir: &str, repo_root: &str) {
        self.app
            .world_mut()
            .get_mut::<Tab>(self.tab)
            .unwrap()
            .startup_dir = Some(project_dir.to_string());
        self.app.world_mut().entity_mut(self.tab).insert((
            TabWorkspace {
                project_dir: project_dir.to_string(),
            },
            TabWorktree {
                repo_root: repo_root.to_string(),
                checkout_dir: project_dir.to_string(),
                branch: "vmux/test".to_string(),
                base_ref: "main".to_string(),
            },
        ));
        self.app.update();
    }

    fn select_managed_worktree(&mut self, project_dir: &str, checkout_dir: &str, repo_root: &str) {
        self.app
            .world_mut()
            .get_mut::<Tab>(self.tab)
            .unwrap()
            .startup_dir = Some(checkout_dir.to_string());
        self.app.world_mut().entity_mut(self.tab).insert((
            TabWorkspace {
                project_dir: project_dir.to_string(),
            },
            TabWorktree {
                repo_root: repo_root.to_string(),
                checkout_dir: checkout_dir.to_string(),
                branch: "vmux/test".to_string(),
                base_ref: "main".to_string(),
            },
        ));
        self.app.update();
    }

    fn checkouts(&self, space_id: &str) -> Vec<Option<String>> {
        self.app
            .world()
            .iter_entities()
            .find_map(|entity| entity.get::<SpaceConfig>())
            .unwrap()
            .spaces
            .get(space_id)
            .map(|space| space.projects.iter().map(|p| p.checkout.clone()).collect())
            .unwrap_or_default()
    }

    fn remembered(&self, space_id: &str) -> Option<String> {
        let space = self
            .app
            .world()
            .iter_entities()
            .find_map(|entity| entity.get::<SpaceConfig>())
            .unwrap()
            .spaces
            .get(space_id)?;
        Option::<&str>::from(space).map(str::to_string)
    }

    fn listed(&self, space_id: &str) -> Vec<String> {
        self.app
            .world()
            .iter_entities()
            .find_map(|entity| entity.get::<SpaceConfig>())
            .unwrap()
            .spaces
            .get(space_id)
            .map(|space| space.projects.iter().map(|p| p.path.clone()).collect())
            .unwrap_or_default()
    }

    fn known(&self) -> Vec<String> {
        self.app
            .world()
            .iter_entities()
            .find_map(|entity| entity.get::<SpaceConfig>())
            .unwrap()
            .projects
            .iter()
            .map(|p| p.path.clone())
            .collect()
    }

    fn drain_saves(&mut self) -> usize {
        self.app
            .world_mut()
            .resource_mut::<Messages<SettingsSaveRequest>>()
            .drain()
            .count()
    }
}

struct GitProjectRowsFixture {
    _root: vmux_test::TempDir,
    cloud: PathBuf,
    cloud_worktree: PathBuf,
    dashboard: PathBuf,
}

impl GitProjectRowsFixture {
    fn start() -> Self {
        let root = vmux_test::TempDir::new("vmux-space-git").unwrap();
        let cloud = root.create_dir("vmux-cloud").unwrap();
        let dashboard = root.create_dir("dashboard").unwrap();
        let cloud_checkout = CheckoutInfo::try_from(InitCheckout(&cloud)).unwrap();
        <()>::try_from(InitialSnapshot(&cloud_checkout, "Initial")).unwrap();
        let branch = String::try_from(&cloud_checkout).unwrap();
        let cloud_worktree = root.path().join("vmx-206");
        WorktreeInfo::try_from((
            &cloud_checkout,
            cloud_worktree.as_path(),
            "vmux/test",
            branch.as_str(),
        ))
        .unwrap();
        CheckoutInfo::try_from(InitCheckout(&dashboard)).unwrap();
        let client = cloud.join("client");
        fs::create_dir_all(&client).unwrap();
        CheckoutInfo::try_from(InitCheckout(&client)).unwrap();
        fs::create_dir_all(cloud.join(".git/modules")).unwrap();
        Self {
            _root: root,
            cloud,
            cloud_worktree,
            dashboard,
        }
    }

    fn row(&self, path: &Path, active: bool) -> ProjectRow {
        let path = path.to_string_lossy().into_owned();
        ProjectRow {
            identity: path.clone(),
            label: Path::new(&path)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
            display_path: path.clone(),
            path,
            depth: 0,
            is_active: active,
            is_worktree: false,
            missing: false,
            branch: String::new(),
            kind: ProjectRowKind::Project,
            expanded: false,
        }
    }
}

#[test]
fn git_projects_show_top_level_repositories_once() {
    let fixture = GitProjectRowsFixture::start();
    let non_repository = fixture._root.path().join("notes");
    fs::create_dir_all(&non_repository).unwrap();
    let rows = vec![
        fixture.row(&fixture.cloud_worktree, true),
        fixture.row(&fixture.cloud, false),
        fixture.row(&fixture.cloud.join("client"), false),
        fixture.row(&fixture.cloud.join(".git/modules"), false),
        fixture.row(&fixture.dashboard, false),
        fixture.row(&non_repository, false),
    ];

    let projection =
        SpaceProjectCatalog::from((rows.as_slice(), &discovery::read_repository_roots(&rows)))
            .repositories;

    assert_eq!(
        projection
            .iter()
            .map(|row| row.label.as_str())
            .collect::<Vec<_>>(),
        ["vmux-cloud", "dashboard"]
    );
    assert_eq!(
        projection[0].path,
        fixture
            .cloud_worktree
            .canonicalize()
            .unwrap()
            .to_string_lossy()
    );
    assert!(projection[0].is_active);
    assert!(projection[0].is_worktree);
    let cloud = fixture.cloud.canonicalize().unwrap();
    let cloud_path = cloud.to_string_lossy();
    assert_eq!(
        String::from(&IdenticonSpec::from(projection[0].as_ref())),
        String::from(&IdenticonSpec::from(cloud_path.as_ref()))
    );
    assert_eq!(projection[0].display_path, DisplayPath::project(cloud));
}

#[test]
fn repository_discovery_preserves_project_identity_and_custom_name() {
    let fixture = GitProjectRowsFixture::start();
    let mut row = fixture.row(&fixture.cloud_worktree, true);
    row.identity = "project-identity".into();
    row.label = "Product workspace".into();
    let rows = [row];
    let projected =
        SpaceProjectCatalog::from((rows.as_slice(), &discovery::read_repository_roots(&rows)))
            .selector;
    assert_eq!(projected[0].identity, "project-identity");
    assert_eq!(projected[0].label, "Product workspace");
    assert_eq!(
        projected[0].path,
        fixture
            .cloud_worktree
            .canonicalize()
            .unwrap()
            .to_string_lossy()
    );
}

#[test]
fn distinct_project_ids_keep_their_names_and_working_directories_in_one_repository() {
    let fixture = GitProjectRowsFixture::start();
    let frontend = fixture.cloud.join("frontend");
    let backend = fixture.cloud.join("backend");
    fs::create_dir(&frontend).unwrap();
    fs::create_dir(&backend).unwrap();
    let mut first = fixture.row(&frontend, true);
    first.identity = "vmux://projects/frontend".to_string();
    first.label = "Product UI".to_string();
    let mut second = fixture.row(&backend, false);
    second.identity = "vmux://projects/backend".to_string();
    second.label = "Product API".to_string();

    let rows = [first, second];
    let projected =
        SpaceProjectCatalog::from((rows.as_slice(), &discovery::read_repository_roots(&rows)))
            .selector;
    assert_eq!(projected.len(), 2);
    assert_eq!(projected[0].label, "Product UI");
    assert_eq!(
        projected[0].path,
        frontend.canonicalize().unwrap().display().to_string()
    );
    assert_eq!(projected[1].label, "Product API");
    assert_eq!(
        projected[1].path,
        backend.canonicalize().unwrap().display().to_string()
    );
}

#[test]
fn project_catalog_collapses_internal_and_linked_repository_paths() {
    let fixture = GitProjectRowsFixture::start();
    let notes = fixture._root.path().join("notes");
    fs::create_dir_all(&notes).unwrap();
    let rows = vec![
        fixture.row(&fixture.cloud_worktree, true),
        fixture.row(&fixture.cloud, false),
        fixture.row(&fixture.cloud.join("client"), false),
        fixture.row(&fixture.cloud.join(".git/modules"), false),
        fixture.row(&fixture.dashboard, false),
        fixture.row(&notes, false),
    ];

    let projected =
        SpaceProjectCatalog::from((rows.as_slice(), &discovery::read_repository_roots(&rows)))
            .selector;

    assert_eq!(
        projected
            .iter()
            .map(|row| row.label.as_str())
            .collect::<Vec<_>>(),
        ["vmux-cloud", "dashboard", "notes"]
    );
    assert_eq!(
        projected[0].path,
        fixture
            .cloud_worktree
            .canonicalize()
            .unwrap()
            .to_string_lossy()
    );
    assert!(projected[0].is_active);
}

#[test]
fn layout_rows_keep_only_catalog_roots_and_the_active_tree() {
    let fixture = GitProjectRowsFixture::start();
    let mut source = vec![
        fixture.row(&fixture.cloud_worktree, true),
        fixture.row(&fixture.cloud, false),
        fixture.row(&fixture.cloud.join("client"), false),
        fixture.row(&fixture.dashboard, false),
    ];
    let mut child = fixture.row(&fixture.cloud_worktree.join("src"), false);
    child.depth = 1;
    child.kind = ProjectRowKind::Directory;
    source.insert(1, child.clone());
    let roots = SpaceProjectCatalog::from((
        source.as_slice(),
        &discovery::read_repository_roots(&source),
    ))
    .selector;

    let rows = SpaceLayoutProjects::from((roots.as_slice(), source.as_slice())).0;

    assert_eq!(
        rows.iter()
            .filter(|row| row.depth == 0)
            .map(|row| row.label.as_str())
            .collect::<Vec<_>>(),
        ["vmux-cloud", "dashboard"]
    );
    assert!(rows.iter().any(|row| row.path == child.path));
}

#[test]
fn project_picker_starts_at_the_nearest_existing_directory() {
    let root = vmux_test::TempDir::new("vmux-space-picker").unwrap();
    let existing = root.create_dir("projects").unwrap();
    let missing = existing.join("github.com/vmux-ai/vmux");

    assert_eq!(
        PathBuf::from(PickerDirectory(&existing, &missing.to_string_lossy())),
        existing
    );
}

#[test]
fn adding_a_project_starts_in_the_project_catalog() {
    let root = vmux_test::TempDir::new("vmux-space-add-proj").unwrap();
    let projects = root.create_dir("projects").unwrap();
    assert_eq!(PathBuf::from(PickerDirectory(&projects, "")), projects);
}

#[test]
fn a_toggle_opens_the_directory_on_the_space_that_owns_the_pane() {
    let mut fixture = Fixture::start("work");
    let pane = fixture.pane.to_bits().to_string();

    fixture.toggle("/tmp/alpha/src", pane.clone());
    assert_eq!(fixture.open_dirs(), vec!["/tmp/alpha/src".to_string()]);

    fixture.toggle("/tmp/alpha/src", pane);
    assert!(
        fixture.open_dirs().is_empty(),
        "toggling the same directory again closes it"
    );
}

#[test]
fn a_toggle_that_names_no_pane_opens_nothing() {
    let mut fixture = Fixture::start("work");

    fixture.toggle("/tmp/alpha/src", String::new());

    assert!(
        fixture.open_dirs().is_empty(),
        "the side sheet names its pane, and the space is reached through it"
    );
}

#[test]
fn directory_history_never_registers_a_project_or_supplies_selector_entries() {
    let root = vmux_test::TempDir::new("vmux-space-history").unwrap();
    let history = root.path().join("client");
    let official = root.path().join("official");
    fs::create_dir_all(&history).unwrap();
    fs::create_dir_all(&official).unwrap();
    let mut fixture = Fixture::start("work");
    fixture.select(&history.to_string_lossy());
    let directory = ProjectsDirectory::try_from(root.path().to_path_buf()).unwrap();
    let owner = fixture
        .app
        .world_mut()
        .spawn((
            ProjectsRoot(directory.clone()),
            Root(directory.0.clone()),
            Ready,
        ))
        .id();
    fixture.app.world_mut().write_message(ProjectChanged {
        root: directory.0.clone(),
    });
    fixture.app.update();
    assert_eq!(
        fixture
            .app
            .world_mut()
            .query_filtered::<Entity, Or<(
                With<PendingProjectSave>,
                With<PendingProjectRemoval>,
                With<PendingProjectArchive>,
            )>>()
            .iter(fixture.app.world())
            .count(),
        0
    );
    let rows = fixture
        .app
        .world()
        .get::<SpaceLayoutProjects>(fixture.space)
        .map(|rows| rows.0.clone())
        .unwrap_or_default();
    assert!(rows.is_empty());

    fixture.app.world_mut().spawn((
        Project,
        Registered,
        ProjectId("vmux://projects/official".to_string()),
        Name::new("Official project"),
        Cwd(official.clone()),
        Repository(None),
        Revision(1),
        ChildOf(owner),
    ));
    fixture.app.world_mut().write_message(ProjectChanged {
        root: directory.0.clone(),
    });
    fixture.app.update();
    let rows = fixture
        .app
        .world()
        .get::<SpaceLayoutProjects>(fixture.space)
        .map(|rows| rows.0.clone())
        .unwrap_or_default();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].label, "Official project");
    assert_eq!(rows[0].identity, "vmux://projects/official");
    assert!(history.is_dir());
}

#[test]
fn active_project_tree_is_visible_without_a_persisted_toggle() {
    let root = vmux_test::TempDir::new("vmux-space-tree").unwrap();
    let project = root.path().join("project");
    fs::create_dir_all(project.join("src")).unwrap();
    let path = project.to_string_lossy().into_owned();
    let mut settings = SpaceConfig::default();
    settings.spaces.insert(
        "work".to_string(),
        SpaceOverrides {
            projects: vec![SpaceProject::from(path.clone())],
            active_project: Some(path.clone()),
            ..Default::default()
        },
    );
    let mut app = App::new();
    app.add_plugins((TimePlugin, vmux_ecs::OperationPlugin, SpaceProjectPlugin))
        .add_message::<SettingsSaveRequest>();
    app.world_mut().spawn(settings);
    let directory = ProjectsDirectory::try_from(root.path().to_path_buf()).unwrap();
    let owner = app
        .world_mut()
        .spawn((
            ProjectsRoot(directory.clone()),
            Root(directory.0.clone()),
            Ready,
        ))
        .id();
    app.world_mut().spawn((
        Project,
        Registered,
        ProjectId("vmux://projects/official".to_string()),
        Name::new("Project"),
        Cwd(project),
        Repository(None),
        Revision(1),
        ChildOf(owner),
    ));
    let expanded_space = app
        .world_mut()
        .spawn((
            Space,
            SpaceId("work".to_string()),
            ExpandedProjectDirs(vec![path]),
        ))
        .id();
    let fresh_space = app
        .world_mut()
        .spawn((Space, SpaceId("work".to_string())))
        .id();
    app.update();

    let expanded = app
        .world()
        .get::<SpaceLayoutProjects>(expanded_space)
        .unwrap()
        .0
        .clone();
    let fresh = app
        .world()
        .get::<SpaceLayoutProjects>(fresh_space)
        .unwrap()
        .0
        .clone();

    assert!(expanded[0].expanded);
    assert!(expanded.len() > 1);
    assert!(fresh[0].expanded);
    assert!(fresh.len() > 1);
}

#[test]
fn recording_a_project_marks_the_settings_changed() {
    let mut fixture = Fixture::start("work");

    fixture.select("/tmp/alpha");
    assert!(
        fixture.app.world().resource::<SawSettingsChange>().0,
        "the effective startup dir is recomputed off this flag, so a bypassed write strands it"
    );

    fixture.select("/tmp/alpha");
    assert!(
        !fixture.app.world().resource::<SawSettingsChange>().0,
        "reselecting the same project changes nothing and must not churn"
    );
}

#[test]
fn selecting_a_project_records_it_against_the_space() {
    let mut fixture = Fixture::start("work");
    fixture.select("/tmp/alpha");
    assert_eq!(fixture.remembered("work").as_deref(), Some("/tmp/alpha"));
    assert_eq!(fixture.drain_saves(), 1);
}

#[test]
fn reselecting_the_same_project_does_not_ask_for_another_save() {
    let mut fixture = Fixture::start("work");
    fixture.select("/tmp/alpha");
    assert_eq!(fixture.drain_saves(), 1);
    fixture.select("/tmp/alpha");
    assert_eq!(fixture.drain_saves(), 0);
}

#[test]
fn switching_project_keeps_the_previous_one_in_the_list() {
    let mut fixture = Fixture::start("work");
    fixture.select("/tmp/alpha");
    fixture.select("/tmp/beta");

    assert_eq!(fixture.listed("work"), ["/tmp/alpha", "/tmp/beta"]);
    assert_eq!(fixture.remembered("work").as_deref(), Some("/tmp/beta"));
}

#[test]
fn reselecting_an_earlier_project_promotes_it_without_duplicating() {
    let mut fixture = Fixture::start("work");
    fixture.select("/tmp/alpha");
    fixture.select("/tmp/beta");
    fixture.select("/tmp/alpha");

    assert_eq!(
        fixture.listed("work"),
        ["/tmp/alpha", "/tmp/beta"],
        "the list keeps the order projects were first seen in"
    );
    assert_eq!(fixture.remembered("work").as_deref(), Some("/tmp/alpha"));
}

#[test]
fn a_selected_project_is_also_remembered_across_spaces() {
    let mut fixture = Fixture::start("work");
    fixture.select("/tmp/alpha");
    fixture.select("/tmp/beta");

    assert_eq!(
        fixture.known(),
        ["/tmp/beta", "/tmp/alpha"],
        "the global list is most-recent-first so a new space can offer them"
    );
}

#[test]
fn a_worktree_becomes_the_checkout_of_the_repository_it_came_from() {
    let mut fixture = Fixture::start("work");
    fixture.select_worktree("/worktrees/a1b2", "/repo/dashboard");

    assert_eq!(
        fixture.listed("work"),
        ["/repo/dashboard"],
        "a worktree is a checkout of its repository, not a project of its own"
    );
    assert_eq!(
        fixture.checkouts("work"),
        [Some("/worktrees/a1b2".to_string())]
    );
    assert_eq!(
        fixture.remembered("work").as_deref(),
        Some("/worktrees/a1b2"),
        "the tab is working in the worktree, so that is what the space is on"
    );
}

#[test]
fn a_managed_worktree_records_the_tab_cwd_as_the_checkout() {
    let mut fixture = Fixture::start("work");
    fixture.select_managed_worktree("/repo/dashboard", "/worktrees/a1b2", "/repo/dashboard");

    assert_eq!(
        fixture.checkouts("work"),
        [Some("/worktrees/a1b2".to_string())]
    );
    assert_eq!(
        fixture.remembered("work"),
        Some("/worktrees/a1b2".to_string())
    );
}

#[test]
fn a_worktree_listed_plainly_folds_into_its_repository_once_it_is_known() {
    let mut fixture = Fixture::start("work");
    fixture.select("/worktrees/a1b2");
    assert_eq!(fixture.listed("work"), ["/worktrees/a1b2"]);

    fixture.select_worktree("/worktrees/a1b2", "/repo/dashboard");

    assert_eq!(
        fixture.listed("work"),
        ["/repo/dashboard"],
        "the plain entry is replaced, never left beside the repository"
    );
    assert_eq!(
        fixture.checkouts("work"),
        [Some("/worktrees/a1b2".to_string())]
    );
}

#[test]
fn a_project_belongs_to_the_space_that_selected_it() {
    let mut work = Fixture::start("work");
    work.select("/tmp/alpha");
    let mut play = Fixture::start("play");
    play.select("/tmp/beta");

    assert_eq!(work.listed("work"), ["/tmp/alpha"]);
    assert_eq!(play.listed("play"), ["/tmp/beta"]);
    assert!(play.listed("work").is_empty());
}

#[test]
fn canonical_project_entities_scan_git_facts_and_project_rows_without_cached_registry() {
    let git = GitProjectRowsFixture::start();
    let mut fixture = Fixture::start("work");
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.space)
        .insert(Active);
    let directory = ProjectsDirectory::try_from(git._root.path().to_path_buf()).unwrap();
    let owner = fixture
        .app
        .world_mut()
        .spawn((
            ProjectsRoot(directory.clone()),
            Root(directory.0.clone()),
            Ready,
        ))
        .id();
    let project = fixture
        .app
        .world_mut()
        .spawn((
            Project,
            Registered,
            ProjectId("vmux://projects/cloud".to_string()),
            Name::new("Cloud"),
            Cwd(git.cloud_worktree.clone()),
            Repository(None),
            Revision(1),
            ChildOf(owner),
        ))
        .id();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        fixture.app.update();
        if fixture
            .app
            .world()
            .get::<ProjectRepositoryFact>(project)
            .is_some()
        {
            break;
        }
        assert!(Instant::now() < deadline);
        thread::yield_now();
    }
    fixture.app.update();

    let catalog = fixture
        .app
        .world()
        .get::<SpaceProjectCatalog>(fixture.space)
        .unwrap();
    let selector = catalog.selector.clone();
    let repositories = catalog.repositories.clone();
    assert_eq!(selector.len(), 1);
    assert_eq!(selector[0].label, "Cloud");
    assert!(selector[0].is_worktree);
    assert_eq!(repositories.len(), 1);
    assert_eq!(repositories[0].identity, "vmux://projects/cloud");
    let roots = fixture
        .app
        .world_mut()
        .query::<&CommandBarProjectRoots>()
        .single(fixture.app.world())
        .unwrap();
    assert_eq!(
        roots.roots,
        vec![
            git.cloud_worktree
                .canonicalize()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        ]
    );
}

#[test]
fn configured_space_projects_filter_visible_projects_per_space() {
    let root = vmux_test::TempDir::new("vmux-space-filter").unwrap();
    let alpha = root.path().join("alpha");
    let beta = root.path().join("beta");
    let gamma = root.path().join("gamma");
    fs::create_dir_all(&alpha).unwrap();
    fs::create_dir_all(&beta).unwrap();
    fs::create_dir_all(&gamma).unwrap();
    let alpha_path = alpha.to_string_lossy().into_owned();
    let beta_path = beta.to_string_lossy().into_owned();
    let gamma_path = gamma.to_string_lossy().into_owned();

    let mut settings = SpaceConfig::default();
    settings.spaces.insert(
        "vmux".into(),
        SpaceOverrides {
            projects: vec![
                SpaceProject::from(alpha_path.clone()),
                SpaceProject::from(beta_path.clone()),
            ],
            active_project: Some(alpha_path.clone()),
            ..Default::default()
        },
    );
    settings.spaces.insert(
        "mistral".into(),
        SpaceOverrides {
            projects: vec![SpaceProject::from(gamma_path.clone())],
            active_project: Some(gamma_path.clone()),
            ..Default::default()
        },
    );

    let mut app = App::new();
    app.add_plugins((TimePlugin, vmux_ecs::OperationPlugin, SpaceProjectPlugin))
        .add_message::<SettingsSaveRequest>();
    app.world_mut().spawn(settings);
    let directory = ProjectsDirectory::try_from(root.path().to_path_buf()).unwrap();
    let owner = app
        .world_mut()
        .spawn((
            ProjectsRoot(directory.clone()),
            Root(directory.0.clone()),
            Ready,
        ))
        .id();
    for (id, name, dir) in [
        ("vmux://projects/alpha", "Alpha", alpha),
        ("vmux://projects/beta", "Beta", beta),
        ("vmux://projects/gamma", "Gamma", gamma),
    ] {
        app.world_mut().spawn((
            Project,
            Registered,
            ProjectId(id.to_string()),
            Name::new(name),
            Cwd(dir),
            Repository(None),
            Revision(1),
            ChildOf(owner),
        ));
    }
    let vmux_space = app.world_mut().spawn((Space, SpaceId("vmux".into()))).id();
    let mistral_space = app
        .world_mut()
        .spawn((Space, SpaceId("mistral".into())))
        .id();
    let fresh_space = app.world_mut().spawn((Space, SpaceId("fresh".into()))).id();
    app.update();

    for (space, expected) in [
        (vmux_space, &["Alpha", "Beta"][..]),
        (mistral_space, &["Gamma"]),
        (fresh_space, &["Alpha", "Beta", "Gamma"]),
    ] {
        let labels: Vec<&str> = app
            .world()
            .get::<SpaceSelectorProjects>(space)
            .unwrap()
            .0
            .iter()
            .map(|r| r.label.as_str())
            .collect();
        assert_eq!(labels, expected);
    }
}

#[test]
fn pending_repo_root_links_to_space_and_clears_when_space_despawns() {
    #[derive(Resource, Default)]
    struct Observed(Option<(Entity, Vec<Entity>)>);

    let mut fixture = Fixture::start("work");
    fixture.app.init_resource::<Observed>();
    fixture.app.add_observer(
        |trigger: On<Insert<PendingSpaceRepoRoots>>,
         targets: Query<&PendingSpaceRepoRoots>,
         mut observed: ResMut<Observed>| {
            let space = trigger.event_target();
            let linked = targets
                .get(space)
                .map(|target| target.iter().collect::<Vec<_>>())
                .unwrap_or_default();
            observed.0 = Some((space, linked));
        },
    );
    fixture.select("/tmp/pending-rel-check");
    assert_eq!(
        fixture.app.world().resource::<Observed>().0,
        Some((fixture.space, vec![fixture.tab]))
    );

    let other_space = fixture
        .app
        .world_mut()
        .spawn((Space, SpaceId("other".into())))
        .id();
    let (tx, rx) = mpsc::channel::<()>();
    let pool = &fixture
        .app
        .world()
        .resource::<vmux_git::Runtime>()
        .interactive;
    let task =
        vmux_git::GitTask::try_from((pool, None, move || rx.recv().err().map(|_| String::new())))
            .unwrap();
    fixture.app.world_mut().entity_mut(fixture.tab).insert((
        PendingRepoRoot {
            space: fixture.space,
            dir: "/tmp/pending-despawn-check".to_string(),
        },
        RepoRootTask(task),
    ));
    assert_eq!(
        fixture
            .app
            .world()
            .get::<PendingSpaceRepoRoots>(fixture.space)
            .unwrap()
            .iter()
            .collect::<Vec<_>>(),
        vec![fixture.tab]
    );

    fixture
        .app
        .world_mut()
        .entity_mut(fixture.tab)
        .insert(ChildOf(other_space));
    fixture.app.world_mut().despawn(fixture.space);

    assert!(
        fixture
            .app
            .world()
            .get::<PendingRepoRoot>(fixture.tab)
            .is_none()
    );
    let _ = tx.send(());
    fixture.app.update();
    assert!(
        fixture
            .app
            .world()
            .get::<RepoRootTask>(fixture.tab)
            .is_none()
    );
    assert_eq!(fixture.remembered("other"), None);
}

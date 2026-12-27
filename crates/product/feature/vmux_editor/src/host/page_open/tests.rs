use super::*;
use bevy_ecs::message::Messages;
use vmux_contract::event::FileOpenEvent;
use vmux_ecs::PageOpenId;
use vmux_ecs::UiEvent;

use super::super::explorer::{ExplorerState, TabsPlugin};
use super::super::file_lifecycle::FileDir;
use crate::host::navigation::NavigationPlugin;

struct PageOpenFixture;

fn commit_ready_handoffs(
    ready: Query<
        (
            Entity,
            &ChildOf,
            &vmux_contract::layout::surface::SurfaceHandoff,
            Option<&vmux_ecs::PageMetadata>,
        ),
        (
            With<vmux_ecs::page::PageReady>,
            With<vmux_contract::layout::surface::SurfacePaintReady>,
            With<vmux_contract::layout::surface::SurfacePresentationReady>,
        ),
    >,
    mut commands: Commands,
) {
    for (surface, parent, handoff, metadata) in &ready {
        for previous in &handoff.previous {
            commands.entity(*previous).try_despawn();
        }
        commands.entity(surface).remove::<(
            vmux_contract::layout::surface::SurfaceHandoff,
            vmux_ecs::PageTransition,
        )>();
        commands
            .entity(parent.parent())
            .remove::<vmux_contract::layout::surface::Transition>()
            .insert(vmux_contract::layout::surface::Current {
                surface: Some(surface),
                metadata: metadata.cloned().unwrap_or_default(),
            });
    }
}

impl PageOpenFixture {
    fn app() -> App {
        let mut app = App::new();
        app.add_plugins((
            (
                bevy_app::TaskPoolPlugin::default(),
                bevy_time::TimePlugin,
                vmux_test::TestCorePlugins,
                vmux_ecs::page::PagePlugin,
            ),
            NavigationPlugin,
            TabsPlugin,
            PageOpenPlugin,
        ))
        .add_systems(Update, commit_ready_handoffs);

        app
    }

    fn task(app: &mut App, stack: Entity, url: &str) -> PageOpenTask {
        let id = PageOpenId::new();
        app.world_mut().entity_mut(stack).insert(PageNavigation(id));
        PageOpenTask {
            id,
            stack,
            url: url.to_string(),
            request_id: None,
        }
    }

    fn spawn(app: &mut App, stack: Entity, url: &str) -> Entity {
        let task = Self::task(app, stack, url);
        app.world_mut().spawn(task).id()
    }
}

struct EditorStack {
    app: App,
    stack: Entity,
}

impl EditorStack {
    fn empty() -> Self {
        let mut app = PageOpenFixture::app();
        let stack = app.world_mut().spawn_empty().id();
        Self { app, stack }
    }

    fn showing(url: &str) -> Self {
        let mut stack = Self::empty();
        stack.open(url);
        stack
    }

    fn open(&mut self, url: &str) {
        PageOpenFixture::spawn(&mut self.app, self.stack, url);
        self.app.update();
        let incoming = self
            .app
            .world()
            .get::<Children>(self.stack)
            .unwrap()
            .iter()
            .find(|child| {
                self.app
                    .world()
                    .get::<vmux_contract::layout::surface::SurfaceHandoff>(*child)
                    .is_some()
            });
        if let Some(incoming) = incoming {
            self.app.world_mut().entity_mut(incoming).insert((
                vmux_ecs::page::PageReady {},
                vmux_contract::layout::surface::SurfacePaintReady,
                vmux_contract::layout::surface::SurfacePresentationReady,
            ));
            self.app.update();
        }
        self.app.update();
    }

    fn pages(&mut self) -> Vec<Entity> {
        let mut pages = Vec::new();
        let mut query = self
            .app
            .world_mut()
            .query::<(Entity, &ChildOf, &FileView)>();
        for (entity, child_of, _) in query.iter(self.app.world()) {
            if child_of.0 == self.stack {
                pages.push(entity);
            }
        }
        pages
    }

    fn page(&mut self) -> Entity {
        let pages = self.pages();
        assert_eq!(pages.len(), 1);
        pages[0]
    }

    fn path(&self, page: Entity) -> PathBuf {
        self.app.world().get::<FileView>(page).unwrap().path.clone()
    }

    fn goto_line(&self, page: Entity) -> Option<u32> {
        let goto = self.app.world().get::<PendingGoto>(page)?;
        Some(goto.line())
    }

    fn open_editors(&self, page: Entity) -> Vec<PathBuf> {
        self.app
            .world()
            .get::<ExplorerState>(page)
            .unwrap()
            .open_editors
            .clone()
    }

    fn url(&self, page: Entity) -> String {
        self.app
            .world()
            .get::<PageMetadata>(page)
            .unwrap()
            .url
            .clone()
    }

    fn select(&mut self, page: Entity, path: &Path) {
        self.app.world_mut().trigger(UiEvent {
            page,
            payload: FileOpenEvent {
                path: path.to_string_lossy().into_owned(),
            },
        });
        self.app.update();
    }
}

#[test]
fn file_open_records_history_visit() {
    let mut app = PageOpenFixture::app();
    let stack = app.world_mut().spawn_empty().id();
    PageOpenFixture::spawn(&mut app, stack, "file:///etc/hostname#L3");
    app.update();
    let messages = app
        .world()
        .resource::<Messages<vmux_contract::event::RecordVisitRequest>>();
    let mut cursor = messages.get_cursor();
    let recorded: Vec<_> = cursor.read(messages).collect();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].url, "file:///etc/hostname");
    assert_eq!(recorded[0].title, "hostname");
}

#[test]
fn inner_editor_close_and_reopen_keep_the_page_and_page_archive_restores_all_tabs() {
    let mut stack = EditorStack::showing("file:///tmp/first.rs");
    stack.open("file:///tmp/second.rs");
    let page = stack.page();
    let close = vmux_ecs::page::CloseItemRequest::new(page);
    stack.app.world_mut().trigger(close.clone());
    stack.app.world_mut().flush();
    stack.app.update();
    assert!(close.handled.load(std::sync::atomic::Ordering::Acquire));
    assert_eq!(stack.pages(), vec![page]);
    assert_eq!(
        stack.open_editors(page),
        vec![PathBuf::from("/tmp/first.rs")]
    );
    let reopen = vmux_ecs::page::ReopenItemRequest::new(page, 0);
    stack.app.world_mut().trigger(reopen.clone());
    stack.app.world_mut().flush();
    stack.app.update();
    assert!(reopen.handled.load(std::sync::atomic::Ordering::Acquire));
    assert_eq!(
        stack.open_editors(page),
        vec![
            PathBuf::from("/tmp/first.rs"),
            PathBuf::from("/tmp/second.rs")
        ]
    );
    let archive = stack.app.world_mut().spawn_empty().id();
    stack
        .app
        .world_mut()
        .trigger(vmux_ecs::page::ArchiveCaptureRequest {
            archive,
            source: page,
        });
    stack.app.world_mut().flush();
    stack.app.world_mut().entity_mut(page).despawn();
    stack
        .app
        .world_mut()
        .trigger(vmux_ecs::page::ArchiveRestoreRequest {
            stack: stack.stack,
            archive,
        });
    stack.app.world_mut().flush();
    stack.open("file:///tmp/second.rs");
    let restored = stack.page();
    assert_eq!(
        stack.open_editors(restored),
        vec![
            PathBuf::from("/tmp/first.rs"),
            PathBuf::from("/tmp/second.rs")
        ]
    );
    assert_eq!(stack.path(restored), PathBuf::from("/tmp/second.rs"));
}

#[test]
fn files_root_uses_projects_only_without_a_working_directory() {
    let projects = vmux_test::TestTempDir::new("vmux-ed-src-host-page-open-tests").unwrap();
    let knowledge = vmux_test::TestTempDir::new("vmux-ed-src-host-page-open-tests").unwrap();

    let target =
        FilePageTarget::resolve("file://", Ok(projects.path()), knowledge.path(), None, None)
            .unwrap();

    assert_eq!(target.path.as_deref(), Some(projects.path()));
    assert!(target.error.is_empty());
}

#[test]
fn code_page_opens_the_readme_in_the_owning_spaces_working_directory() {
    let working = vmux_test::TestTempDir::new("vmux-ed-src-host-page-open-tests").unwrap();
    let readme = working.path().join("README.md");
    std::fs::write(&readme, "# Workspace\n").unwrap();
    std::fs::create_dir(working.path().join("src")).unwrap();
    std::fs::write(working.path().join("src/main.rs"), "fn main() {}\n").unwrap();
    let mut stack = EditorStack::empty();
    let tab = stack
        .app
        .world_mut()
        .spawn(vmux_contract::layout::tab::Tab {
            name: "Workspace".to_string(),
            startup_dir: Some(working.path().to_string_lossy().into_owned()),
        })
        .id();
    stack
        .app
        .world_mut()
        .entity_mut(stack.stack)
        .insert(ChildOf(tab));

    stack.open("file://");

    let page = stack.page();
    assert_eq!(stack.path(page), readme);
    assert_eq!(
        stack.url(page),
        crate::host::editor::FileViewPath(&readme).url()
    );
    stack.open("vmux://files/");
    let page = stack.page();
    assert_eq!(stack.path(page), working.path().join("README.md"));
}

#[test]
fn code_bookmark_uses_the_spaces_project_instead_of_the_legacy_root_directory() {
    let project = vmux_test::TestTempDir::new("vmux-ed-src-host-page-open-tests").unwrap();
    let readme = project.path().join("README.md");
    std::fs::write(&readme, "# Project\n").unwrap();
    let mut stack = EditorStack::empty();
    let space = stack
        .app
        .world_mut()
        .spawn((
            vmux_contract::layout::space::Space,
            vmux_contract::layout::space::EffectiveStartupDir(Some(project.path().to_path_buf())),
        ))
        .id();
    let tab = stack
        .app
        .world_mut()
        .spawn((
            vmux_contract::layout::tab::Tab {
                name: "Project".into(),
                startup_dir: Some("/".into()),
            },
            ChildOf(space),
        ))
        .id();
    stack
        .app
        .world_mut()
        .entity_mut(stack.stack)
        .insert(ChildOf(tab));
    stack.open("file:///");
    let page = stack.page();
    assert_eq!(stack.path(page), readme);
}

#[test]
fn code_bookmark_opens_the_selected_worktrees_readme() {
    let repository = vmux_test::TestTempDir::new("vmux-ed-src-host-page-open-tests").unwrap();
    let checkout = vmux_test::TestTempDir::new("vmux-ed-src-host-page-open-tests").unwrap();
    std::fs::write(repository.path().join("README.md"), "# Main\n").unwrap();
    let readme = checkout.path().join("README.md");
    std::fs::write(&readme, "# Feature\n").unwrap();
    let mut stack = EditorStack::empty();
    let tab = stack
        .app
        .world_mut()
        .spawn((
            vmux_contract::layout::tab::Tab {
                name: "Project".into(),
                startup_dir: Some("/".into()),
            },
            vmux_contract::layout::tab::TabWorkspace {
                project_dir: repository.path().to_string_lossy().into_owned(),
            },
            vmux_contract::layout::tab::TabWorktree {
                repo_root: repository.path().to_string_lossy().into_owned(),
                checkout_dir: checkout.path().to_string_lossy().into_owned(),
                branch: "feature".into(),
                base_ref: "main".into(),
            },
        ))
        .id();
    stack
        .app
        .world_mut()
        .entity_mut(stack.stack)
        .insert(ChildOf(tab));
    stack.open("file:///");
    let page = stack.page();
    assert_eq!(stack.path(page), readme);
}

#[test]
fn project_code_entry_prefers_readme_without_changing_directory_navigation() {
    let directory = vmux_test::TestTempDir::new("vmux-ed-src-host-page-open-tests").unwrap();
    let readme = directory.path().join("README.md");
    std::fs::write(&readme, "# Project").unwrap();
    let url = vmux_path::FileUrl::from_path(directory.path(), None, None, None);
    let normal =
        FilePageTarget::resolve(&url, Ok(directory.path()), directory.path(), None, None).unwrap();
    assert_eq!(normal.path.as_deref(), Some(directory.path()));
    let entry = FilePageTarget::resolve(
        &format!("{url}?vmux-entry=1"),
        Ok(directory.path()),
        directory.path(),
        None,
        None,
    )
    .unwrap();
    assert_eq!(entry.path, Some(readme));
}

#[test]
fn code_landing_uses_an_entry_file_then_the_directory_without_a_readme() {
    let working = vmux_test::TestTempDir::new("vmux-ed-src-host-page-open-tests").unwrap();
    assert_eq!(CodeDirectory(working.path()).select(), working.path());
    std::fs::create_dir(working.path().join("src")).unwrap();
    let entry = working.path().join("src/main.rs");
    std::fs::write(&entry, "fn main() {}\n").unwrap();
    assert_eq!(CodeDirectory(working.path()).select(), entry);
}

#[test]
fn claims_files_url_and_attaches_fileview() {
    let mut app = PageOpenFixture::app();
    let stack = app.world_mut().spawn_empty().id();
    let task = PageOpenFixture::spawn(&mut app, stack, "file:///etc/hostname");
    app.update();
    assert!(app.world().get::<PageOpenHandled>(task).is_some());
    let mut query = app.world_mut().query::<(&ChildOf, &FileView)>();
    let found: Vec<_> = query
        .iter(app.world())
        .filter(|(child_of, _)| child_of.0 == stack)
        .map(|(_, file)| file.path.clone())
        .collect();
    assert_eq!(found, vec![PathBuf::from("/etc/hostname")]);
}

#[test]
fn opening_editor_retains_the_previous_surface_until_paint() {
    let mut app = PageOpenFixture::app();
    let navigation = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn(vmux_contract::PageNavigation(navigation))
        .id();
    let previous = app.world_mut().spawn((Browser, ChildOf(stack))).id();
    app.world_mut().spawn(PageOpenTask {
        id: navigation,
        stack,
        url: "file:///etc/hostname".to_string(),
        request_id: None,
    });

    app.update();

    assert!(app.world().get_entity(previous).is_ok());
    assert!(
        app.world()
            .get::<vmux_contract::layout::surface::SurfaceBlocked>(previous)
            .is_some()
    );
    let incoming = app
        .world()
        .get::<Children>(stack)
        .unwrap()
        .iter()
        .find(|child| *child != previous)
        .unwrap();
    assert!(app.world().get::<FileView>(incoming).is_some());
    assert!(
        app.world()
            .get::<vmux_contract::layout::surface::SurfaceHandoff>(incoming)
            .is_some()
    );
    assert_eq!(
        app.world().get::<Visibility>(incoming),
        Some(&Visibility::Hidden)
    );
}

#[test]
fn ignores_non_files_url() {
    let mut app = PageOpenFixture::app();
    let stack = app.world_mut().spawn_empty().id();
    let task = PageOpenFixture::spawn(&mut app, stack, "vmux://terminal/");
    app.update();
    assert!(app.world().get::<PageOpenHandled>(task).is_none());
}

#[test]
fn opening_another_file_navigates_the_editor_already_in_the_stack() {
    let mut stack = EditorStack::showing("file:///etc/hostname");
    let page = stack.page();
    stack.open("file:///etc/hosts#L12");
    assert_eq!(stack.pages(), vec![page]);
    assert_eq!(stack.path(page), PathBuf::from("/etc/hosts"));
    assert_eq!(stack.goto_line(page), Some(11));
    assert_eq!(
        stack.open_editors(page),
        vec![PathBuf::from("/etc/hostname"), PathBuf::from("/etc/hosts")]
    );
}

#[test]
fn knowledge_page_opens_its_landing_note() {
    let mut stack = EditorStack::showing(vmux_contract::knowledge::KNOWLEDGE_PAGE_URL);
    let page = stack.page();
    let root = vmux_profile::ProfilePaths::current()
        .config()
        .join("knowledge");
    let expected = KnowledgeLanding(&root)
        .select(std::iter::empty())
        .unwrap_or(root);

    assert_eq!(
        vmux_path::FileUrl::parse(&stack.url(page)).and_then(|url| url.path()),
        Some(expected)
    );
    assert_eq!(
        stack.app.world().get::<vmux_contract::WorkspaceKind>(page),
        Some(&vmux_contract::WorkspaceKind::Knowledge)
    );
}

#[test]
fn opening_the_same_knowledge_file_as_code_updates_its_workspace_context() {
    let mut stack = EditorStack::showing(vmux_contract::knowledge::KNOWLEDGE_PAGE_URL);
    let page = stack.page();
    let file_url = stack.url(page);

    stack.open(&file_url);

    assert_eq!(stack.pages(), vec![page]);
    assert_eq!(
        stack.app.world().get::<vmux_contract::WorkspaceKind>(page),
        Some(&vmux_contract::WorkspaceKind::Editor)
    );
    assert_eq!(
        stack
            .app
            .world()
            .get::<vmux_contract::WorkspaceKind>(stack.stack),
        Some(&vmux_contract::WorkspaceKind::Editor)
    );
}

#[test]
fn restoring_a_knowledge_file_accepts_task_or_stack_restore_ownership() {
    let directory = vmux_test::TestTempDir::new("vmux-ed-src-host-page-open-tests").unwrap();
    let path = directory.path().join("note.md");
    std::fs::write(&path, "# Note\n").unwrap();
    for restore_on_stack in [false, true] {
        let mut stack = EditorStack::empty();
        stack
            .app
            .world_mut()
            .entity_mut(stack.stack)
            .insert(vmux_contract::WorkspaceKind::Knowledge);
        let url = vmux_path::FileUrl::from_path(&path, None, None, None);
        let task = PageOpenFixture::task(&mut stack.app, stack.stack, &url);
        if restore_on_stack {
            stack
                .app
                .world_mut()
                .entity_mut(stack.stack)
                .insert(PageRestore);
            stack.app.world_mut().spawn(task);
        } else {
            stack.app.world_mut().spawn((task, PageRestore));
        }

        stack.app.update();
        stack.app.update();

        let page = stack.page();
        assert_eq!(
            stack.app.world().get::<vmux_contract::WorkspaceKind>(page),
            Some(&vmux_contract::WorkspaceKind::Knowledge)
        );
    }
}

#[test]
fn knowledge_landing_prefers_the_most_recent_note() {
    let root = vmux_test::TestTempDir::new("vmux-ed-src-host-page-open-tests").unwrap();
    let older = root.path().join("older.md");
    let recent = root.path().join("recent.md");
    std::fs::write(&older, "older").unwrap();
    std::fs::write(&recent, "recent").unwrap();
    let older_metadata = PageMetadata {
        url: vmux_path::FileUrl::from_path(&older, None, None, None),
        ..Default::default()
    };
    let recent_metadata = PageMetadata {
        url: vmux_path::FileUrl::from_path(&recent, None, None, None),
        ..Default::default()
    };
    let older_visit = LastVisitedAt(10);
    let recent_visit = LastVisitedAt(20);

    assert_eq!(
        KnowledgeLanding(root.path()).select(
            [
                (&older_metadata, &older_visit),
                (&recent_metadata, &recent_visit),
            ]
            .into_iter(),
        ),
        Some(recent)
    );
}

#[test]
fn knowledge_landing_uses_welcome_before_the_directory() {
    let root = vmux_test::TestTempDir::new("vmux-ed-src-host-page-open-tests").unwrap();
    let welcome = root.path().join("welcome.md");
    std::fs::write(&welcome, "welcome").unwrap();

    assert_eq!(
        KnowledgeLanding(root.path()).select(std::iter::empty()),
        Some(welcome)
    );
}

#[test]
fn selecting_a_note_updates_the_file_url() {
    let mut stack = EditorStack::showing(vmux_contract::knowledge::KNOWLEDGE_PAGE_URL);
    let page = stack.page();

    stack.select(page, Path::new("/tmp/note.md"));

    assert_eq!(stack.url(page), "file:///tmp/note.md");
}

#[test]
fn reopening_the_file_already_shown_keeps_the_page_loaded_and_adds_no_tab() {
    let mut stack = EditorStack::showing("file:///etc/hostname");
    let page = stack.page();
    stack.app.world_mut().entity_mut(page).insert(FileDir {
        entries: Vec::new(),
    });
    stack.open("file:///etc/hostname#L7");
    assert_eq!(stack.pages(), vec![page]);
    assert!(stack.app.world().get::<FileDir>(page).is_some());
    assert_eq!(stack.goto_line(page), Some(6));
    assert_eq!(
        stack.open_editors(page),
        vec![PathBuf::from("/etc/hostname")]
    );
}

#[test]
fn a_stack_holding_no_editor_page_retires_its_surface_after_the_new_one_paints() {
    let mut stack = EditorStack::empty();
    let occupant = stack.app.world_mut().spawn(ChildOf(stack.stack)).id();
    stack.open("file:///etc/hostname");
    assert!(stack.app.world().get_entity(occupant).is_err());
    let page = stack.page();
    assert_eq!(stack.path(page), PathBuf::from("/etc/hostname"));
}

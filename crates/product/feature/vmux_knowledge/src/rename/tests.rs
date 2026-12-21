use std::time::{Duration, Instant};

use super::*;
use crate::graph::KnowledgeNote;
use crate::{KnowledgeIndex, MaterializeKnowledge, RawSnapshot};

#[derive(Resource, Default)]
struct Completed(Option<Result<(), String>>);

impl Completed {
    fn capture(trigger: On<KnowledgeRenameComplete>, mut completed: ResMut<Self>) {
        completed.0 = Some(trigger.result.clone());
    }
}

struct RenameFixture {
    directory: tempfile::TempDir,
    app: App,
    owner: Entity,
    old: PathBuf,
    new: PathBuf,
}

impl RenameFixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(directory.path().join("projects")).unwrap();
        let root = directory.path().canonicalize().unwrap();
        let old = root.join("projects/alpha.md");
        let new = root.join("projects/renamed.md");
        std::fs::write(
            &old,
            "---\ntitle: Alpha\n---\n# Overview\nSelf [[#Overview]]\n",
        )
        .unwrap();
        std::fs::write(
            root.join("projects/source-a.md"),
            "See [[Alpha#Overview|the overview]] and ![[Alpha#Overview|embed]].\n",
        )
        .unwrap();
        std::fs::write(
            root.join("projects/source-b.md"),
            "Other [[Alpha]] and [[Missing Note]].\n",
        )
        .unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            crate::KnowledgeGraphPlugin,
            KnowledgeRenamePlugin,
        ))
        .init_resource::<Completed>()
        .add_observer(Completed::capture);
        let owner = app.world_mut().spawn(KnowledgeIndex::default()).id();
        app.world_mut().flush();
        app.world_mut().trigger(MaterializeKnowledge {
            entity: owner,
            snapshot: RawSnapshot::capture(&root).unwrap(),
        });
        app.world_mut().flush();
        app.world_mut().trigger(PrepareKnowledgeRename {
            entity: owner,
            old: old.clone(),
            new: new.clone(),
        });
        app.world_mut().flush();
        Self {
            directory,
            app,
            owner,
            old,
            new,
        }
    }

    fn apply(&mut self) {
        std::fs::rename(&self.old, &self.new).unwrap();
        self.app.world_mut().trigger(ApplyKnowledgeRename {
            entity: self.owner,
            old: self.old.clone(),
            new: self.new.clone(),
        });
        self.app.world_mut().flush();
    }

    fn tick(&mut self) {
        self.app.update();
    }

    fn finish(&mut self) -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(3);
        while self.app.world().resource::<Completed>().0.is_none() && Instant::now() < deadline {
            self.tick();
            std::thread::yield_now();
        }
        assert_eq!(
            self.app
                .world_mut()
                .query::<&RewriteTask>()
                .iter(self.app.world())
                .count(),
            0
        );
        self.app
            .world_mut()
            .resource_mut::<Completed>()
            .0
            .take()
            .expect("rename IO must drain and report completion")
    }
}

#[test]
fn rename_rewrites_resolved_links_and_preserves_labels_embeds_and_self_anchors() {
    let mut fixture = RenameFixture::new();
    fixture.apply();
    fixture.finish().unwrap();
    let first =
        std::fs::read_to_string(fixture.directory.path().join("projects/source-a.md")).unwrap();
    assert!(first.contains("[[projects/renamed#Overview|the overview]]"));
    assert!(first.contains("![[projects/renamed#Overview|embed]]"));
    let second =
        std::fs::read_to_string(fixture.directory.path().join("projects/source-b.md")).unwrap();
    assert!(second.contains("[[projects/renamed]]"));
    assert!(second.contains("[[Missing Note]]"));
    assert!(
        std::fs::read_to_string(&fixture.new)
            .unwrap()
            .contains("[[#Overview]]")
    );
}

#[test]
fn directory_rename_relocates_each_source_file_before_rewriting_its_links() {
    let mut fixture = RenameFixture::new();
    fixture.old = fixture.directory.path().join("projects");
    fixture.new = fixture.directory.path().join("renamed");
    fixture.app.world_mut().trigger(PrepareKnowledgeRename {
        entity: fixture.owner,
        old: fixture.old.clone(),
        new: fixture.new.clone(),
    });
    fixture.app.world_mut().flush();
    fixture.apply();
    fixture.finish().unwrap();
    let first = std::fs::read_to_string(fixture.new.join("source-a.md")).unwrap();
    assert!(first.contains("[[renamed/alpha#Overview|the overview]]"));
    let second = std::fs::read_to_string(fixture.new.join("source-b.md")).unwrap();
    assert!(second.contains("[[renamed/alpha]]"));
    assert!(
        std::fs::read_to_string(fixture.new.join("alpha.md"))
            .unwrap()
            .contains("[[#Overview]]")
    );
}

#[test]
fn changed_link_bytes_are_refused_without_overwriting_the_newer_source() {
    let mut fixture = RenameFixture::new();
    fixture.apply();
    let source = fixture.directory.path().join("projects/source-a.md");
    let current = "Changed See [[Alpha#Overview|the overview]] and ![[Alpha#Overview|embed]].\n";
    std::fs::write(&source, current).unwrap();
    assert!(fixture.finish().is_err());
    assert_eq!(std::fs::read_to_string(source).unwrap(), current);
}

#[test]
fn a_failed_source_stops_later_writes_in_the_existing_source_order() {
    let mut fixture = RenameFixture::new();
    fixture.apply();
    std::fs::remove_file(fixture.directory.path().join("projects/source-a.md")).unwrap();
    assert!(fixture.finish().is_err());
    let second =
        std::fs::read_to_string(fixture.directory.path().join("projects/source-b.md")).unwrap();
    assert_eq!(second, "Other [[Alpha]] and [[Missing Note]].\n");
}

#[test]
fn cancellation_keeps_an_active_write_owned_until_drain_and_refuses_future_writes() {
    let mut fixture = RenameFixture::new();
    fixture.apply();
    let first = fixture
        .app
        .world_mut()
        .query::<(Entity, &KnowledgeNote)>()
        .iter(fixture.app.world())
        .find(|(_, note)| note.path.ends_with("source-a.md"))
        .map(|(entity, _)| entity)
        .unwrap();
    let (release, resume) = std::sync::mpsc::channel();
    let (started, ready) = std::sync::mpsc::channel();
    let task = IoTaskPool::get().spawn(async move {
        started.send(()).unwrap();
        resume.recv_timeout(Duration::from_secs(3)).unwrap();
        Ok(())
    });
    ready.recv_timeout(Duration::from_secs(2)).unwrap();
    fixture
        .app
        .world_mut()
        .entity_mut(first)
        .insert(RewriteTask(task));
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.owner)
        .insert(OperationState::Canceled);
    fixture.tick();
    assert!(fixture.app.world().get::<RewriteTask>(first).is_some());
    assert!(fixture.app.world().resource::<Completed>().0.is_none());
    release.send(()).unwrap();
    assert!(fixture.finish().is_err());
    let second =
        std::fs::read_to_string(fixture.directory.path().join("projects/source-b.md")).unwrap();
    assert_eq!(second, "Other [[Alpha]] and [[Missing Note]].\n");
}

#[test]
fn rename_rewrites_relative_markdown_links_and_preserves_formatted_labels_and_external_urls() {
    let mut fixture = RenameFixture::new();
    let root = fixture.directory.path().canonicalize().unwrap();
    std::fs::write(
        root.join("projects/source-a.md"),
        "See [**the overview**](alpha.md#overview \"Tip\"), [Web](https://vmux.ai), and `[[Alpha]]`.\n",
    )
    .unwrap();
    std::fs::write(
        root.join("outside.md"),
        "Outside [Alpha](projects/alpha.md#overview) and [Self](#top).\n",
    )
    .unwrap();
    fixture.app.world_mut().trigger(MaterializeKnowledge {
        entity: fixture.owner,
        snapshot: RawSnapshot::capture(&root).unwrap(),
    });
    fixture.app.world_mut().flush();
    fixture.new = root.join("archive/renamed.md");
    std::fs::create_dir_all(root.join("archive")).unwrap();
    fixture.app.world_mut().trigger(PrepareKnowledgeRename {
        entity: fixture.owner,
        old: fixture.old.clone(),
        new: fixture.new.clone(),
    });
    fixture.app.world_mut().flush();
    fixture.apply();
    fixture.finish().unwrap();
    let source_a = std::fs::read_to_string(root.join("projects/source-a.md")).unwrap();
    assert_eq!(
        source_a,
        "See [**the overview**](../archive/renamed.md#overview \"Tip\"), [Web](https://vmux.ai), and `[[Alpha]]`.\n"
    );
    let outside = std::fs::read_to_string(root.join("outside.md")).unwrap();
    assert_eq!(
        outside,
        "Outside [Alpha](archive/renamed.md#overview) and [Self](#top).\n"
    );
}

#[test]
fn rename_updates_reference_definitions_once_and_keeps_extension_on_collision() {
    let mut fixture = RenameFixture::new();
    let root = fixture.directory.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("archive")).unwrap();
    std::fs::write(root.join("projects/draft.markdown"), "# Draft\n").unwrap();
    std::fs::write(root.join("archive/final.md"), "# Existing Final\n").unwrap();
    std::fs::write(
        root.join("projects/source-a.md"),
        "See [One][g], [Two][g], and [Draft](draft).\n\n[g]: alpha.md \"Guide\"\n",
    )
    .unwrap();
    fixture.app.world_mut().trigger(MaterializeKnowledge {
        entity: fixture.owner,
        snapshot: RawSnapshot::capture(&root).unwrap(),
    });
    fixture.app.world_mut().flush();
    fixture.old = root.join("projects/alpha.md");
    fixture.new = root.join("archive/renamed.md");
    fixture.app.world_mut().trigger(PrepareKnowledgeRename {
        entity: fixture.owner,
        old: fixture.old.clone(),
        new: fixture.new.clone(),
    });
    fixture.app.world_mut().flush();
    fixture.apply();
    fixture.finish().unwrap();
    assert_eq!(
        std::fs::read_to_string(root.join("projects/source-a.md")).unwrap(),
        "See [One][g], [Two][g], and [Draft](draft).\n\n[g]: ../archive/renamed.md \"Guide\"\n"
    );

    let draft_old = root.join("projects/draft.markdown");
    let draft_new = root.join("archive/final.markdown");
    fixture.app.world_mut().trigger(MaterializeKnowledge {
        entity: fixture.owner,
        snapshot: RawSnapshot::capture(&root).unwrap(),
    });
    fixture.app.world_mut().flush();
    fixture.old = draft_old;
    fixture.new = draft_new;
    fixture.app.world_mut().trigger(PrepareKnowledgeRename {
        entity: fixture.owner,
        old: fixture.old.clone(),
        new: fixture.new.clone(),
    });
    fixture.app.world_mut().flush();
    fixture.apply();
    fixture.finish().unwrap();
    assert_eq!(
        std::fs::read_to_string(root.join("projects/source-a.md")).unwrap(),
        "See [One][g], [Two][g], and [Draft](../archive/final.markdown).\n\n[g]: ../archive/renamed.md \"Guide\"\n"
    );
}

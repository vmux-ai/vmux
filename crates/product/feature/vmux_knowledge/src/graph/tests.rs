use super::*;
use crate::{RawNote, RawSnapshot};
use bevy_ecs::system::RunSystemOnce;
use vmux_contract::event::{NoteBlockKind, NoteInline};
use vmux_test::TestTempDir;

struct GraphFixture {
    directory: TestTempDir,
    app: App,
    owner: Entity,
}

impl GraphFixture {
    fn new() -> Self {
        let directory = TestTempDir::new("vmux-knowledge-graph").unwrap();
        directory
            .write_file(
                "projects/alpha.md",
                "---\ntitle: Alpha Project\naliases: [Alpha, A Project]\n---\n\n# Overview\n\nAlpha body ^alpha-block\n",
            )
            .unwrap();
        directory
            .write_file(
                "projects/source.md",
                "# Source\n\nSee [[Alpha#Overview|the overview]] and [[Missing Note]].\n",
            )
            .unwrap();
        directory
            .write_file(
                "projects/mention.md",
                "Alpha Project appears without a link.\n",
            )
            .unwrap();
        let mut app = App::new();
        app.add_plugins(KnowledgeGraphPlugin);
        let owner = app
            .world_mut()
            .spawn((KnowledgeIndex::default(), LiveKnowledge))
            .id();
        app.world_mut().flush();
        let mut fixture = Self {
            directory,
            app,
            owner,
        };
        fixture.refresh();
        fixture
    }

    fn refresh(&mut self) {
        let snapshot = RawSnapshot::capture(self.directory.path()).unwrap();
        self.app.world_mut().trigger(MaterializeKnowledge {
            entity: self.owner,
            snapshot,
        });
        self.app.world_mut().flush();
    }

    fn note(&mut self, path: &str) -> Entity {
        let path = self.directory.path().join(path);
        let path = std::path::PathBuf::from(PathIdentity::resolve(path));
        self.app
            .world_mut()
            .query::<(Entity, &KnowledgeNote, &ChildOf)>()
            .iter(self.app.world())
            .find(|(_, note, owner)| owner.parent() == self.owner && note.path == path)
            .map(|(entity, _, _)| entity)
            .unwrap()
    }
}

#[test]
fn resolves_titles_aliases_headings_and_safe_candidates_through_canonical_entities() {
    let mut fixture = GraphFixture::new();
    let owner = fixture.owner;
    let source = fixture.directory.path().join("projects/source.md");
    let expected = std::path::PathBuf::from(PathIdentity::resolve(
        fixture.directory.path().join("projects/Missing Note.md"),
    ));
    let (resolved, missing, block) = fixture
        .app
        .world_mut()
        .run_system_once(move |graph: KnowledgeGraph| {
            (
                graph.resolve(owner, &source, "Alpha", Some("Overview")),
                graph.resolve(owner, &source, "Missing Note", None),
                graph.resolve(owner, &source, "A Project", Some("^alpha-block")),
            )
        })
        .unwrap();
    assert!(resolved.exists);
    assert_eq!(resolved.title, "Alpha Project");
    assert_eq!(resolved.line, Some(5));
    assert_eq!(block.line, Some(7));
    assert!(!missing.exists);
    assert_eq!(missing.path, expected);
}

#[test]
fn backlinks_broken_links_mentions_search_and_completions_use_the_same_note_graph() {
    let mut fixture = GraphFixture::new();
    let owner = fixture.owner;
    let alpha = fixture.directory.path().join("projects/alpha.md");
    let source = fixture.directory.path().join("projects/source.md");
    let (backlinks, broken, mentions, search, completions) = fixture
        .app
        .world_mut()
        .run_system_once(move |graph: KnowledgeGraph| {
            (
                graph.backlinks(owner, &alpha),
                graph.broken_links(owner, &source),
                graph.unlinked_mentions(owner, &alpha, 10),
                graph.search(owner, "overview", 10),
                graph.completions(owner, "alpha", 10),
            )
        })
        .unwrap();
    assert_eq!(backlinks.len(), 1);
    assert_eq!(backlinks[0].title, "Source");
    assert_eq!(broken[0].target, "Missing Note");
    assert_eq!(mentions.len(), 1);
    assert_eq!(mentions[0].title, "mention");
    assert_eq!(search[0].title, "Alpha Project");
    assert_eq!(
        completions,
        [("Alpha Project".to_string(), "projects/alpha".to_string())]
    );
}

#[test]
fn refresh_preserves_note_identity_and_retires_removed_references() {
    let mut fixture = GraphFixture::new();
    let alpha = fixture.note("projects/alpha.md");
    let source = fixture.note("projects/source.md");
    std::fs::remove_file(fixture.directory.path().join("projects/source.md")).unwrap();
    std::fs::write(
        fixture.directory.path().join("projects/alpha.md"),
        "# Replaced\n\nNew body\n",
    )
    .unwrap();
    fixture.refresh();
    assert_eq!(fixture.note("projects/alpha.md"), alpha);
    assert!(fixture.app.world().get_entity(source).is_err());
    let owner = fixture.owner;
    let path = fixture.directory.path().join("projects/alpha.md");
    let (resolved, backlinks) = fixture
        .app
        .world_mut()
        .run_system_once(move |graph: KnowledgeGraph| {
            (
                graph.resolve(owner, &path, "Replaced", None),
                graph.backlinks(owner, &path),
            )
        })
        .unwrap();
    assert_eq!(resolved.title, "Replaced");
    assert!(backlinks.is_empty());
}

#[test]
fn anchor_parsing_ignores_fences_and_requires_terminal_whitespace_delimited_blocks() {
    let mut fixture = GraphFixture::new();
    std::fs::write(
        fixture.directory.path().join("projects/alpha.md"),
        "# Alpha\nvalid ^block-id\n2^10\nx ^ y\n`code ^bad`\n```\n# Hidden\n````\n# Visible\n",
    )
    .unwrap();
    fixture.refresh();
    let owner = fixture.owner;
    let source = fixture.directory.path().join("projects/source.md");
    let (valid, invalid, fenced, visible) = fixture
        .app
        .world_mut()
        .run_system_once(move |graph: KnowledgeGraph| {
            (
                graph.resolve(owner, &source, "Alpha", Some("^block-id")),
                graph.resolve(owner, &source, "Alpha", Some("^bad")),
                graph.resolve(owner, &source, "Alpha", Some("Hidden")),
                graph.resolve(owner, &source, "Alpha", Some("Visible")),
            )
        })
        .unwrap();
    assert_eq!(valid.line, Some(1));
    assert!(invalid.line.is_none());
    assert!(fenced.line.is_none());
    assert_eq!(visible.line, Some(8));
}

#[test]
fn scoped_rename_catalog_does_not_replace_the_live_catalog_and_retirement_is_scoped() {
    let mut fixture = GraphFixture::new();
    let live_note = fixture.note("projects/alpha.md");
    let scope = fixture
        .app
        .world_mut()
        .spawn(KnowledgeIndex::default())
        .id();
    let root = fixture.directory.path().canonicalize().unwrap();
    let snapshot = RawSnapshot {
        root: root.clone(),
        files: vec![RawNote {
            path: root.join("projects/alpha.md"),
            text: "# Scoped title\n".to_string(),
        }],
    };
    fixture.app.world_mut().trigger(MaterializeKnowledge {
        entity: scope,
        snapshot,
    });
    fixture.app.world_mut().flush();
    let live = fixture.owner;
    let source = root.join("projects/source.md");
    let (public, scoped) = fixture
        .app
        .world_mut()
        .run_system_once(move |graph: KnowledgeGraph| {
            (
                graph.resolve(live, &source, "Alpha", None),
                graph.resolve(scope, &source, "Scoped title", None),
            )
        })
        .unwrap();
    assert_eq!(public.title, "Alpha Project");
    assert_eq!(scoped.title, "Scoped title");
    fixture
        .app
        .world_mut()
        .trigger(RetireKnowledge { entity: scope });
    fixture.app.world_mut().flush();
    assert!(fixture.app.world().get::<KnowledgeIndex>(scope).is_none());
    assert_eq!(fixture.note("projects/alpha.md"), live_note);
    assert!(
        fixture
            .app
            .world()
            .get::<KnowledgeIndex>(live)
            .unwrap()
            .loaded
    );
}

#[test]
fn relative_markdown_links_share_resolution_backlinks_broken_state_and_block_projection() {
    let mut fixture = GraphFixture::new();
    std::fs::write(
        fixture.directory.path().join("projects/alpha.md"),
        "---\ntitle: Alpha Project\n---\n\n# Getting Started\n\nBody ^alpha-block\n",
    )
    .unwrap();
    std::fs::write(
        fixture.directory.path().join("projects/source.md"),
        "# Source\n\nRead [Guide](alpha.md#getting-started), [Block](./alpha.md#^alpha-block), [Missing](missing.md), [Escape](../../../etc/passwd), [Web](https://vmux.ai), and `[[Fake]]`.\n",
    )
    .unwrap();
    fixture.refresh();
    let owner = fixture.owner;
    let alpha = fixture.directory.path().join("projects/alpha.md");
    let source = fixture.directory.path().join("projects/source.md");
    let expected_missing = std::path::PathBuf::from(PathIdentity::resolve(
        fixture.directory.path().join("projects/missing.md"),
    ));
    let (backlinks, broken, heading, block, missing, escaped, blocks) = fixture
        .app
        .world_mut()
        .run_system_once(move |graph: KnowledgeGraph| {
            let mut blocks = vec![NoteBlock {
                start_line: 2,
                end_line: 3,
                source: String::new(),
                block: NoteBlockKind::Paragraph {
                    inlines: vec![
                        NoteInline::Link {
                            href: "alpha.md#getting-started".into(),
                            inlines: vec![NoteInline::Strong(vec![NoteInline::Text(
                                "Guide".into(),
                            )])],
                            knowledge: None,
                        },
                        NoteInline::Link {
                            href: "https://vmux.ai".into(),
                            inlines: vec![NoteInline::Text("Web".into())],
                            knowledge: None,
                        },
                    ],
                },
            }];
            graph.resolve_blocks(owner, &source, &mut blocks);
            (
                graph.backlinks(owner, &alpha),
                graph.broken_links(owner, &source),
                graph.resolve_link(
                    owner,
                    &source,
                    LinkSyntax::Markdown,
                    "alpha.md",
                    Some("getting-started"),
                ),
                graph.resolve_link(
                    owner,
                    &source,
                    LinkSyntax::Markdown,
                    "./alpha.md",
                    Some("^alpha-block"),
                ),
                graph.resolve_link(owner, &source, LinkSyntax::Markdown, "missing.md", None),
                graph.resolve_link(
                    owner,
                    &source,
                    LinkSyntax::Markdown,
                    "../../../etc/passwd",
                    None,
                ),
                blocks,
            )
        })
        .unwrap();
    assert_eq!(backlinks.len(), 2);
    assert_eq!(broken.len(), 2);
    assert_eq!(broken[0].target, "missing.md");
    assert!(heading.exists);
    assert_eq!(heading.line, Some(4));
    assert!(block.exists);
    assert_eq!(block.line, Some(6));
    assert!(!missing.exists);
    assert_eq!(missing.path, expected_missing);
    assert!(!escaped.exists);
    assert!(escaped.path.as_os_str().is_empty());
    let NoteBlockKind::Paragraph { inlines } = &blocks[0].block else {
        panic!("expected paragraph");
    };
    assert!(matches!(
        &inlines[0],
        NoteInline::Link {
            knowledge: Some(target),
            ..
        } if target.exists && target.line == Some(4)
    ));
    assert!(matches!(
        &inlines[1],
        NoteInline::Link {
            knowledge: None,
            ..
        }
    ));
}

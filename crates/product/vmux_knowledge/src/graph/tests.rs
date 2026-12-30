use super::*;
use crate::markdown::NoteBlocks;
use crate::{RawNote, RawSnapshot};
use vmux_contract::event::{NoteBlock, NoteBlockKind, NoteInline};
use vmux_ecs::Order;
use vmux_markdown::LinkSyntax;
use vmux_path::PathIdentity;
use vmux_test::TempDir;

struct GraphFixture {
    directory: TempDir,
    app: App,
    owner: Entity,
}

impl GraphFixture {
    fn new() -> Self {
        let directory = TempDir::new("vmux-knowledge-graph").unwrap();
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
        let snapshot = RawSnapshot::try_from(self.directory.path()).unwrap();
        self.app.world_mut().trigger(MaterializeKnowledge {
            entity: self.owner,
            snapshot,
        });
        self.app.world_mut().flush();
    }

    fn note(&mut self, path: &str) -> Entity {
        let path = self.directory.path().join(path);
        let path = PathBuf::from(PathIdentity::resolve(path));
        self.app
            .world_mut()
            .query::<(Entity, &KnowledgeNote, &ChildOf)>()
            .iter(self.app.world())
            .find(|(_, note, owner)| owner.parent() == self.owner && note.path == path)
            .map(|(entity, _, _)| entity)
            .unwrap()
    }

    fn resolve_link(
        &self,
        owner: Entity,
        source: &Path,
        syntax: LinkSyntax,
        note: &str,
        anchor: Option<&str>,
    ) -> KnowledgeResolvedLink {
        let world = self.app.world();
        let index = world.get::<KnowledgeIndex>(owner);
        let lookup = world.get::<Lookup>(owner);
        let entity = index.zip(lookup).and_then(|(index, lookup)| {
            ResolvedNoteEntity::from((index, lookup, source, syntax, note)).0
        });
        let Some(entity) = entity else {
            return KnowledgeResolvedLink::from(MissingLinkResolution(index, source, syntax, note));
        };
        let target = world.get::<KnowledgeNote>(entity).unwrap();
        let name = world.get::<Name>(entity).unwrap();
        let target_anchors = world
            .get::<Children>(entity)
            .map(|children| {
                children
                    .iter()
                    .filter_map(|child| world.get::<Anchor>(child))
                    .collect()
            })
            .unwrap_or_default();
        let line = MatchedAnchorLine::from((anchor, target_anchors)).0;
        KnowledgeResolvedLink {
            path: target.path.clone(),
            title: name.as_str().to_string(),
            line,
            exists: true,
        }
    }

    fn resolve(
        &self,
        owner: Entity,
        source: &Path,
        note: &str,
        anchor: Option<&str>,
    ) -> KnowledgeResolvedLink {
        self.resolve_link(owner, source, LinkSyntax::Wiki, note, anchor)
    }

    fn backlinks(&self, owner: Entity, path: &Path) -> Vec<KnowledgeBacklink> {
        let world = self.app.world();
        let canonical = PathBuf::from(PathIdentity::resolve(path));
        let Some(target) = world
            .get::<KnowledgeIndex>(owner)
            .zip(world.get::<Lookup>(owner))
            .and_then(|(index, lookup)| {
                ResolvedNoteEntity::from((index, lookup, canonical.as_path(), LinkSyntax::Wiki, ""))
                    .0
            })
        else {
            return Vec::new();
        };
        let Some(incoming) = world.get::<IncomingLinks>(target) else {
            return Vec::new();
        };
        let mut results = Vec::new();
        for link_entity in incoming.iter() {
            let Some(link) = world.get::<NoteLink>(link_entity) else {
                continue;
            };
            let Some(parent) = world.get::<ChildOf>(link_entity) else {
                continue;
            };
            let Some(order) = world.get::<Order>(link_entity) else {
                continue;
            };
            let source_entity = parent.parent();
            let (Some(note), Some(name), Some(source_order), Some(note_owner)) = (
                world.get::<KnowledgeNote>(source_entity),
                world.get::<Name>(source_entity),
                world.get::<Order>(source_entity),
                world.get::<ChildOf>(source_entity),
            ) else {
                continue;
            };
            if note_owner.parent() != owner {
                continue;
            }
            results.push((
                source_order.0,
                order.0,
                KnowledgeBacklink {
                    path: note.path.clone(),
                    title: name.as_str().to_string(),
                    line: link.line,
                    preview: link.preview.clone(),
                    unlinked: false,
                },
            ));
        }
        results.sort_by(|left, right| {
            left.2
                .title
                .to_lowercase()
                .cmp(&right.2.title.to_lowercase())
                .then(left.2.line.cmp(&right.2.line))
                .then(left.0.cmp(&right.0))
                .then(left.1.cmp(&right.1))
        });
        results.into_iter().map(|(_, _, result)| result).collect()
    }

    fn broken_links(&self, owner: Entity, path: &Path) -> Vec<KnowledgeBrokenLink> {
        let world = self.app.world();
        let canonical = PathBuf::from(PathIdentity::resolve(path));
        let Some(source) = world
            .get::<KnowledgeIndex>(owner)
            .zip(world.get::<Lookup>(owner))
            .and_then(|(index, lookup)| {
                ResolvedNoteEntity::from((index, lookup, canonical.as_path(), LinkSyntax::Wiki, ""))
                    .0
            })
        else {
            return Vec::new();
        };
        let Some(children) = world.get::<Children>(source) else {
            return Vec::new();
        };
        let mut results = Vec::new();
        for entity in children.iter() {
            if world.get::<LinkTarget>(entity).is_none()
                && let (Some(link), Some(order)) =
                    (world.get::<NoteLink>(entity), world.get::<Order>(entity))
            {
                results.push((
                    order.0,
                    KnowledgeBrokenLink {
                        target: link.link.note.clone(),
                        line: link.line,
                    },
                ));
            }
        }
        results.sort_by_key(|(order, _)| *order);
        results.into_iter().map(|(_, result)| result).collect()
    }

    fn unlinked_mentions(
        &mut self,
        owner: Entity,
        path: &Path,
        limit: usize,
    ) -> Vec<KnowledgeBacklink> {
        let linked: HashSet<PathBuf> = self
            .backlinks(owner, path)
            .into_iter()
            .map(|r| r.path)
            .collect();
        let canonical = PathBuf::from(PathIdentity::resolve(path));
        let world = self.app.world();
        let Some(target) = world
            .get::<KnowledgeIndex>(owner)
            .zip(world.get::<Lookup>(owner))
            .and_then(|(index, lookup)| {
                ResolvedNoteEntity::from((index, lookup, canonical.as_path(), LinkSyntax::Wiki, ""))
                    .0
            })
        else {
            return Vec::new();
        };
        let mut q = self
            .app
            .world_mut()
            .query::<(&KnowledgeNote, &Name, &Order, &ChildOf)>();
        let world = self.app.world();
        let target_note = world.get::<KnowledgeNote>(target).unwrap();
        let target_name = world.get::<Name>(target).unwrap();
        let ordered: Vec<_> = q
            .iter(world)
            .filter(|(_, _, _, parent)| parent.parent() == owner)
            .map(|(note, name, order, _)| (order.0, note, name))
            .collect();
        Vec::<KnowledgeBacklink>::from(UnlinkedMentions {
            canonical_path: canonical.as_path(),
            limit,
            linked: &linked,
            target_note,
            target_name,
            ordered: &ordered,
        })
    }

    fn search(&mut self, owner: Entity, query: &str, limit: usize) -> Vec<KnowledgeSearchHit> {
        let query = query.trim().to_lowercase();
        let terms = query.split_whitespace().collect::<Vec<_>>();
        let matcher = SearchMatcher {
            query: &query,
            terms: &terms,
        };
        let mut q = self
            .app
            .world_mut()
            .query::<(&KnowledgeNote, &Name, &ChildOf)>();
        let mut hits: Vec<_> = q
            .iter(self.app.world())
            .filter(|(_, _, parent)| parent.parent() == owner)
            .filter_map(|(note, name, _)| {
                Option::<KnowledgeSearchHit>::from(SearchMatch(matcher, note, name))
            })
            .collect();
        hits.sort_by(|l, r| {
            r.score
                .cmp(&l.score)
                .then_with(|| l.title.to_lowercase().cmp(&r.title.to_lowercase()))
                .then_with(|| l.path.cmp(&r.path))
        });
        hits.truncate(limit);
        hits
    }

    fn completions(&mut self, owner: Entity, prefix: &str, limit: usize) -> Vec<(String, String)> {
        let prefix = String::from(NoteText(prefix));
        let mut q = self
            .app
            .world_mut()
            .query::<(&KnowledgeNote, &Name, &Order, &ChildOf)>();
        let mut values = Vec::new();
        for (note, name, order, parent) in q.iter(self.app.world()) {
            if parent.parent() != owner {
                continue;
            }
            let title = String::from(NoteText(name.as_str()));
            let relative = String::from(NoteText(&note.relative));
            if prefix.is_empty()
                || title.contains(&prefix)
                || relative.contains(&prefix)
                || note
                    .aliases
                    .iter()
                    .any(|alias| String::from(NoteText(alias)).contains(&prefix))
            {
                values.push((
                    !title.starts_with(&prefix),
                    name.as_str().to_string(),
                    note.relative.clone(),
                    order.0,
                ));
            }
        }
        values.sort_by(|l, r| {
            l.0.cmp(&r.0)
                .then_with(|| l.1.to_lowercase().cmp(&r.1.to_lowercase()))
                .then(l.3.cmp(&r.3))
        });
        values
            .into_iter()
            .take(limit)
            .map(|(_, title, relative, _)| (title, relative))
            .collect()
    }
}

#[test]
fn resolves_titles_aliases_headings_and_safe_candidates_through_canonical_entities() {
    let fixture = GraphFixture::new();
    let owner = fixture.owner;
    let source = fixture.directory.path().join("projects/source.md");
    let expected = PathBuf::from(PathIdentity::resolve(
        fixture.directory.path().join("projects/Missing Note.md"),
    ));
    let resolved = fixture.resolve(owner, &source, "Alpha", Some("Overview"));
    let missing = fixture.resolve(owner, &source, "Missing Note", None);
    let block = fixture.resolve(owner, &source, "A Project", Some("^alpha-block"));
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
    let backlinks = fixture.backlinks(owner, &alpha);
    let broken = fixture.broken_links(owner, &source);
    let mentions = fixture.unlinked_mentions(owner, &alpha, 10);
    let search = fixture.search(owner, "overview", 10);
    let completions = fixture.completions(owner, "alpha", 10);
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
    let resolved = fixture.resolve(owner, &path, "Replaced", None);
    let backlinks = fixture.backlinks(owner, &path);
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
    let valid = fixture.resolve(owner, &source, "Alpha", Some("^block-id"));
    let invalid = fixture.resolve(owner, &source, "Alpha", Some("^bad"));
    let fenced = fixture.resolve(owner, &source, "Alpha", Some("Hidden"));
    let visible = fixture.resolve(owner, &source, "Alpha", Some("Visible"));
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
    let public = fixture.resolve(live, &source, "Alpha", None);
    let scoped = fixture.resolve(scope, &source, "Scoped title", None);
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
    let expected_missing = PathBuf::from(PathIdentity::resolve(
        fixture.directory.path().join("projects/missing.md"),
    ));
    let mut blocks = vec![NoteBlock {
        start_line: 2,
        end_line: 3,
        source: String::new(),
        block: NoteBlockKind::Paragraph {
            inlines: vec![
                NoteInline::Link {
                    href: "alpha.md#getting-started".into(),
                    inlines: vec![NoteInline::Strong(vec![NoteInline::Text("Guide".into())])],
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
    NoteBlocks(&mut blocks).resolve(&mut |syntax, note, anchor| {
        fixture.resolve_link(owner, &source, syntax, note, anchor)
    });
    let backlinks = fixture.backlinks(owner, &alpha);
    let broken = fixture.broken_links(owner, &source);
    let heading = fixture.resolve_link(
        owner,
        &source,
        LinkSyntax::Markdown,
        "alpha.md",
        Some("getting-started"),
    );
    let block = fixture.resolve_link(
        owner,
        &source,
        LinkSyntax::Markdown,
        "./alpha.md",
        Some("^alpha-block"),
    );
    let missing = fixture.resolve_link(owner, &source, LinkSyntax::Markdown, "missing.md", None);
    let escaped = fixture.resolve_link(
        owner,
        &source,
        LinkSyntax::Markdown,
        "../../../etc/passwd",
        None,
    );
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

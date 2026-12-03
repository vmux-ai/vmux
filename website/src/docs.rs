pub struct Doc {
    pub slug: &'static str,
    pub title: &'static str,
    pub group: &'static str,
    pub section: &'static str,
    pub content: &'static str,
}

pub const DOCS: &[Doc] = &[
    Doc {
        slug: "getting-things-done",
        title: "Start with Vmux",
        group: "UX",
        section: "Start here",
        content: include_str!("../../docs/ux/getting-things-done.md"),
    },
    Doc {
        slug: "book-a-flight",
        title: "Find and book a flight",
        group: "UX",
        section: "Workflows",
        content: include_str!("../../docs/ux/book-a-flight.md"),
    },
    Doc {
        slug: "shopping",
        title: "Buy something",
        group: "UX",
        section: "Workflows",
        content: include_str!("../../docs/ux/shopping.md"),
    },
    Doc {
        slug: "cooking",
        title: "Cook dinner",
        group: "UX",
        section: "Workflows",
        content: include_str!("../../docs/ux/cooking.md"),
    },
    Doc {
        slug: "make-a-pr",
        title: "Fix a bug and make a PR",
        group: "UX",
        section: "Workflows",
        content: include_str!("../../docs/ux/make-a-pr.md"),
    },
    Doc {
        slug: "layout",
        title: "Layout",
        group: "UX",
        section: "Features",
        content: include_str!("../../docs/ux/layout.md"),
    },
    Doc {
        slug: "workspace",
        title: "Projects and Sessions",
        group: "UX",
        section: "Features",
        content: include_str!("../../docs/ux/workspace.md"),
    },
    Doc {
        slug: "browser",
        title: "Browser",
        group: "UX",
        section: "Features",
        content: include_str!("../../docs/ux/browser.md"),
    },
    Doc {
        slug: "bookmarks",
        title: "Bookmarks",
        group: "UX",
        section: "Features",
        content: include_str!("../../docs/ux/bookmarks.md"),
    },
    Doc {
        slug: "knowledge",
        title: "Knowledge",
        group: "UX",
        section: "Features",
        content: include_str!("../../docs/ux/knowledge.md"),
    },
    Doc {
        slug: "agents",
        title: "Agents",
        group: "UX",
        section: "Features",
        content: include_str!("../../docs/ux/agents.md"),
    },
    Doc {
        slug: "code-and-git",
        title: "Code and Git",
        group: "UX",
        section: "Features",
        content: include_str!("../../docs/ux/code-and-git.md"),
    },
    Doc {
        slug: "terminal",
        title: "Terminal",
        group: "UX",
        section: "Features",
        content: include_str!("../../docs/ux/terminal.md"),
    },
    Doc {
        slug: "containers",
        title: "VM and Docker",
        group: "UX",
        section: "Features",
        content: include_str!("../../docs/ux/containers.md"),
    },
    Doc {
        slug: "remote",
        title: "Remote access",
        group: "UX",
        section: "Features",
        content: include_str!("../../docs/ux/remote.md"),
    },
    Doc {
        slug: "features",
        title: "Feature flags",
        group: "UX",
        section: "Features",
        content: include_str!("../../docs/ux/features.md"),
    },
    Doc {
        slug: "getting-started",
        title: "Getting started",
        group: "DX",
        section: "Start here",
        content: include_str!("../../docs/dx/getting-started.md"),
    },
    Doc {
        slug: "architecture",
        title: "How Vmux works",
        group: "DX",
        section: "Start here",
        content: include_str!("../../docs/dx/architecture.md"),
    },
    Doc {
        slug: "feature-development",
        title: "Make a change",
        group: "DX",
        section: "Start here",
        content: include_str!("../../docs/dx/feature-development.md"),
    },
    Doc {
        slug: "validation-and-release",
        title: "Test and share a build",
        group: "DX",
        section: "Start here",
        content: include_str!("../../docs/dx/validation-and-release.md"),
    },
    Doc {
        slug: "customization",
        title: "Keep your own version",
        group: "DX",
        section: "Your version",
        content: include_str!("../../docs/dx/customization.md"),
    },
    Doc {
        slug: "framework",
        title: "Overview",
        group: "Framework",
        section: "Get started",
        content: include_str!("../../docs/dx/framework.md"),
    },
    Doc {
        slug: "framework-quickstart",
        title: "Quickstart",
        group: "Framework",
        section: "Get started",
        content: include_str!("../../docs/dx/framework/framework-quickstart.md"),
    },
    Doc {
        slug: "framework-examples",
        title: "Examples",
        group: "Framework",
        section: "Get started",
        content: include_str!("../../docs/dx/framework/framework-examples.md"),
    },
    Doc {
        slug: "framework-core-concepts",
        title: "Core concepts",
        group: "Framework",
        section: "Guides",
        content: include_str!("../../docs/dx/framework/framework-core-concepts.md"),
    },
    Doc {
        slug: "framework-windows-and-pages",
        title: "Windows, pages, and menus",
        group: "Framework",
        section: "Guides",
        content: include_str!("../../docs/dx/framework/framework-windows-and-pages.md"),
    },
    Doc {
        slug: "framework-testing-and-plugins",
        title: "Testing and plugin authoring",
        group: "Framework",
        section: "Guides",
        content: include_str!("../../docs/dx/framework/framework-testing-and-plugins.md"),
    },
    Doc {
        slug: "framework-reference",
        title: "Crates and macros reference",
        group: "Framework",
        section: "Reference",
        content: include_str!("../../docs/dx/framework/framework-reference.md"),
    },
];

impl Doc {
    pub fn find(slug: &str) -> Option<&'static Self> {
        DOCS.iter().find(|doc| doc.slug == slug)
    }

    pub fn neighbors(slug: &str) -> (Option<&'static Self>, Option<&'static Self>) {
        let Some(index) = DOCS.iter().position(|doc| doc.slug == slug) else {
            return (None, None);
        };
        let previous = index.checked_sub(1).and_then(|index| DOCS.get(index));
        (previous, DOCS.get(index + 1))
    }

    pub fn groups() -> Vec<(&'static str, Vec<usize>)> {
        let mut groups: Vec<(&'static str, Vec<usize>)> = Vec::new();
        for (index, doc) in DOCS.iter().enumerate() {
            if let Some((_, entries)) = groups.iter_mut().find(|(group, _)| *group == doc.group) {
                entries.push(index);
            } else {
                groups.push((doc.group, vec![index]));
            }
        }
        groups
    }

    pub fn sections(group: &str) -> Vec<(&'static str, Vec<usize>)> {
        let mut sections: Vec<(&'static str, Vec<usize>)> = Vec::new();
        for (index, doc) in DOCS.iter().enumerate() {
            if doc.group != group {
                continue;
            }
            if let Some((_, entries)) = sections
                .iter_mut()
                .find(|(section, _)| *section == doc.section)
            {
                entries.push(index);
            } else {
                sections.push((doc.section, vec![index]));
            }
        }
        sections
    }

    pub fn target(href: &str) -> String {
        if href.starts_with("http") || href.starts_with('#') || href.starts_with('/') {
            return href.to_string();
        }
        let (path, fragment) = match href.split_once('#') {
            Some((path, fragment)) => (path, Some(fragment)),
            None => (href, None),
        };
        let Some(path) = path.strip_suffix(".md") else {
            return href.to_string();
        };
        let slug = path.rsplit('/').next().unwrap_or(path);
        let route = if slug == "README" {
            "/docs".to_string()
        } else if let Some(doc) = Self::find(slug) {
            format!("/docs/{}", doc.slug)
        } else {
            return href.to_string();
        };
        match fragment {
            Some(fragment) => format!("{route}#{fragment}"),
            None => route,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use super::{DOCS, Doc};

    fn collect_markdown_slugs(dir: &Path, out: &mut BTreeSet<String>) {
        let entries = std::fs::read_dir(dir).expect("read docs directory");
        for entry in entries {
            let path = entry.expect("dir entry").path();
            if path.is_dir() {
                collect_markdown_slugs(&path, out);
            } else if path.extension().is_some_and(|ext| ext == "md") {
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .expect("utf-8 markdown filename");
                assert!(
                    out.insert(stem.to_string()),
                    "duplicate markdown guide stem across docs/ux and docs/dx: {stem} ({})",
                    path.display()
                );
            }
        }
    }

    #[test]
    fn guide_links_resolve_across_categories_without_losing_fragments() {
        for (source, expected) in [
            (
                "../dx/architecture.md#invariants",
                "/docs/architecture#invariants",
            ),
            ("../ux/workspace.md", "/docs/workspace"),
            ("../README.md", "/docs"),
            ("#design-vocabulary", "#design-vocabulary"),
            ("/docs/getting-started", "/docs/getting-started"),
            (
                "https://github.com/vmux-ai/vmux/blob/main/AGENTS.md",
                "https://github.com/vmux-ai/vmux/blob/main/AGENTS.md",
            ),
            ("../not-published.md", "../not-published.md"),
            (
                "../../crates/app/vmux_cli/src/main.rs",
                "../../crates/app/vmux_cli/src/main.rs",
            ),
        ] {
            assert_eq!(Doc::target(source), expected, "{source}");
        }
    }

    #[test]
    fn every_ux_and_dx_guide_in_docs_is_published() {
        let docs_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs");
        let mut expected = BTreeSet::new();
        collect_markdown_slugs(&docs_root.join("ux"), &mut expected);
        collect_markdown_slugs(&docs_root.join("dx"), &mut expected);

        let mut published = BTreeSet::new();
        for doc in DOCS {
            assert!(
                published.insert(doc.slug.to_string()),
                "duplicate slug in website/src/docs.rs: {}",
                doc.slug
            );
        }
        assert_eq!(
            published, expected,
            "website/src/docs.rs must publish every guide under docs/ux and docs/dx"
        );
    }

    #[test]
    fn internal_doc_fragments_match_target_heading_slugs() {
        for doc in DOCS {
            for heading in crate::markdown::headings(doc.content) {
                assert!(!heading.id.is_empty(), "{}: empty heading id", doc.slug);
            }
            for target in [
                "framework-examples.md#ecs-vocabulary-and-state",
                "framework-reference.md#publishable-crates-licensing-and-publish-order",
            ] {
                let resolved = Doc::target(target);
                let (route, fragment) = resolved
                    .split_once('#')
                    .expect("resolved doc link with fragment");
                let slug = route.strip_prefix("/docs/").expect("docs route");
                let target_doc = Doc::find(slug).expect("target doc exists");
                let headings = crate::markdown::headings(target_doc.content);
                assert!(
                    headings.iter().any(|heading| heading.id == fragment),
                    "{target} resolved to missing heading #{fragment} in {}",
                    target_doc.slug
                );
            }
        }
    }
}

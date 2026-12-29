use vmux_api::knowledge::{KnowledgeProperty, KnowledgePropertyKind};
use vmux_markdown::{FrontmatterMetadata, PropertyKind};

#[cfg(feature = "host")]
pub use frontmatter::Frontmatter;
#[cfg(all(test, feature = "host"))]
pub(crate) use links::NoteBlocks;
#[cfg(feature = "host")]
pub(crate) use links::{LinkText, VaultLinkPath};

#[cfg(feature = "host")]
mod frontmatter;
#[cfg(feature = "host")]
mod links;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MarkdownMetadata {
    pub title: String,
    pub aliases: Vec<String>,
    pub properties: Vec<KnowledgeProperty>,
    pub title_line: Option<u32>,
    pub body_offset: usize,
}

impl MarkdownMetadata {
    pub fn from_frontmatter(frontmatter: FrontmatterMetadata) -> Self {
        let mut properties = Vec::with_capacity(frontmatter.properties.len());
        for property in frontmatter.properties {
            properties.push(KnowledgeProperty {
                key: property.key,
                kind: Self::property_kind(property.kind),
                values: property.values,
            });
        }
        Self {
            title: frontmatter.title,
            aliases: frontmatter.aliases,
            properties,
            title_line: frontmatter.title_line,
            body_offset: frontmatter.body_offset,
        }
    }

    pub fn parse(text: &str) -> Self {
        Self::from_frontmatter(FrontmatterMetadata::parse(text))
    }

    fn property_kind(kind: PropertyKind) -> KnowledgePropertyKind {
        match kind {
            PropertyKind::Text => KnowledgePropertyKind::Text,
            PropertyKind::Number => KnowledgePropertyKind::Number,
            PropertyKind::Checkbox => KnowledgePropertyKind::Checkbox,
            PropertyKind::Date => KnowledgePropertyKind::Date,
            PropertyKind::List => KnowledgePropertyKind::List,
            PropertyKind::Link => KnowledgePropertyKind::Link,
            PropertyKind::Tags => KnowledgePropertyKind::Tags,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_markdown_frontmatter_title_and_body() {
        let text = "---\ntitle: \"Page title\"\ntags: [#one]\n---\n\nBody\n";
        let metadata = MarkdownMetadata::parse(text);
        assert_eq!(metadata.title, "Page title");
        assert_eq!(metadata.title_line, Some(1));
        assert_eq!(metadata.properties.len(), 2);
        assert_eq!(metadata.properties[1].kind, KnowledgePropertyKind::Tags);
        assert_eq!(metadata.properties[1].values, ["one"]);
        assert_eq!(text.get(metadata.body_offset..), Some("\nBody\n"));
    }

    #[test]
    fn parses_quoted_titles_and_alias_lists_without_splitting_commas() {
        let text =
            "---\ntitle: \"Research, Notes\"\naliases:\n  - RN\n  - \"Reading Notes\"\n---\n";
        let metadata = MarkdownMetadata::parse(text);
        assert_eq!(metadata.title, "Research, Notes");
        assert_eq!(metadata.aliases, ["RN", "Reading Notes"]);
    }

    #[test]
    fn inline_list_title_keeps_the_title_source_line() {
        let metadata =
            MarkdownMetadata::parse("---\nstatus: draft\ntitle: [Primary, Alias]\n---\n");
        assert_eq!(metadata.title, "Primary");
        assert_eq!(metadata.title_line, Some(2));
    }

    #[test]
    fn ignores_incomplete_or_non_frontmatter_metadata() {
        assert_eq!(
            MarkdownMetadata::parse("# Title\n"),
            MarkdownMetadata::default()
        );
        assert_eq!(
            MarkdownMetadata::parse("---\ntitle: Missing close\n"),
            MarkdownMetadata::default()
        );
    }

    #[test]
    fn parses_typed_frontmatter_properties() {
        let metadata = MarkdownMetadata::parse(
            "---\npublished: true\nrating: 4.5\ndue: 2026-07-25\nrelated: '[[Roadmap]]'\npeople:\n  - Ada\n  - Lin\n---\n",
        );
        let kinds = metadata
            .properties
            .iter()
            .map(|property| property.kind)
            .collect::<Vec<_>>();
        assert_eq!(
            kinds,
            [
                KnowledgePropertyKind::Checkbox,
                KnowledgePropertyKind::Number,
                KnowledgePropertyKind::Date,
                KnowledgePropertyKind::Link,
                KnowledgePropertyKind::List,
            ]
        );
        assert_eq!(metadata.properties[4].values, ["Ada", "Lin"]);
    }
}

use std::path::Path;

use pulldown_cmark::Options;

pub use document::{
    Block, BlockAnchor, CodeBlock, DocumentLink, Heading, Inline, LinkSyntax, ListItem,
    MarkdownDocument, PositionedBlock, TableAlign,
};
pub use frontmatter::{FrontmatterMetadata, FrontmatterProperty, FrontmatterSlot, PropertyKind};
#[cfg(feature = "html")]
pub use html::HtmlRenderer;
pub use inline::{InlineSource, InlineSpanKind, InlineSpanNode};

mod document;
mod frontmatter;
#[cfg(feature = "html")]
mod html;
mod inline;

pub struct MarkdownParser;

impl MarkdownParser {
    pub const fn base_options() -> Options {
        Options::ENABLE_TABLES
            .union(Options::ENABLE_TASKLISTS)
            .union(Options::ENABLE_STRIKETHROUGH)
            .union(Options::ENABLE_FOOTNOTES)
            .union(Options::ENABLE_YAML_STYLE_METADATA_BLOCKS)
    }

    pub const fn document_options() -> Options {
        Self::base_options().union(Options::ENABLE_WIKILINKS)
    }

    pub fn parse_document(source: &str) -> MarkdownDocument {
        MarkdownDocument::parse_with_options(source, Self::document_options())
    }

    pub fn parse_prose(source: &str) -> MarkdownDocument {
        MarkdownDocument::parse_with_options(source, Self::base_options())
    }

    pub fn supports_path(path: &Path) -> bool {
        let Some(extension) = path.extension().and_then(|value| value.to_str()) else {
            return false;
        };
        matches!(
            extension.to_ascii_lowercase().as_str(),
            "md" | "markdown" | "mdx"
        )
    }
}

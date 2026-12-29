use std::path::Path;

use pulldown_cmark::Options;

use crate::Document;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parser(Options);

impl Parser {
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

    pub fn parse_document(source: &str) -> Document {
        Self(Self::document_options()).parse(source)
    }

    pub fn parse_prose(source: &str) -> Document {
        Self(Self::base_options()).parse(source)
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

    fn parse(self, source: &str) -> Document {
        Document::parse_with_options(source, self.0)
    }
}

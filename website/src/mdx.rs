use std::collections::BTreeMap;

pub mod parser;
pub mod render;

#[derive(Clone, Debug, PartialEq)]
pub struct MdxDocument {
    pub frontmatter: BTreeMap<String, String>,
    pub lists: BTreeMap<String, Vec<String>>,
    pub blocks: Vec<MdxBlock>,
}

impl MdxDocument {
    pub fn parse(raw: &str) -> Result<Self, String> {
        parser::parse_document(raw)
    }

    pub fn field(&self, key: &str) -> Option<&str> {
        self.frontmatter.get(key).map(String::as_str)
    }

    pub fn required(&self, key: &str) -> Result<String, String> {
        self.frontmatter
            .get(key)
            .filter(|value| !value.is_empty())
            .cloned()
            .ok_or_else(|| format!("missing required frontmatter field '{key}'"))
    }

    pub fn list(&self, key: &str) -> Vec<String> {
        self.lists.get(key).cloned().unwrap_or_default()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum MdxBlock {
    Heading {
        level: u8,
        text: String,
    },
    Paragraph(String),
    BulletList(Vec<String>),
    Table {
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    CodeFence {
        lang: String,
        label: String,
        code: String,
        toast_key: String,
        try_prompt: Option<String>,
        try_url: Option<String>,
    },
    Tag(MdxTag),
}

#[derive(Clone, Debug, PartialEq)]
pub struct MdxTag {
    pub name: String,
    pub attrs: BTreeMap<String, String>,
    pub body: String,
}

impl MdxTag {
    pub fn attr(&self, key: &str) -> Option<&str> {
        self.attrs.get(key).map(String::as_str)
    }

    pub fn flag(&self, key: &str) -> bool {
        self.attrs
            .get(key)
            .is_some_and(|v| v.is_empty() || v == "true")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_frontmatter_markdown_tables_code_fences_and_mdx_tags() {
        let doc = MdxDocument::parse(
            "---\nslug: sample\ntags: [a, b]\n---\n\n## Heading\n\nParagraph with `code`.\n\n| Col1 | Col2 |\n| --- | --- |\n| v1 | v2 |\n\n```rust label=\"main.rs\" try_prompt=\"Run it\"\nfn main() {}\n```\n\n<Callout kind=\"note\">Hello</Callout>\n",
        )
        .unwrap();
        assert_eq!(doc.field("slug"), Some("sample"));
        assert_eq!(doc.list("tags"), vec!["a", "b"]);
        assert_eq!(doc.blocks.len(), 5);
        assert!(
            matches!(&doc.blocks[0], MdxBlock::Heading { level: 2, text } if text == "Heading")
        );
        assert!(
            matches!(&doc.blocks[2], MdxBlock::Table { headers, rows } if headers.len() == 2 && rows.len() == 1)
        );
        assert!(
            matches!(&doc.blocks[3], MdxBlock::CodeFence { lang, label, .. } if lang == "rust" && label == "main.rs")
        );
        assert!(
            matches!(&doc.blocks[4], MdxBlock::Tag(tag) if tag.name == "Callout" && tag.body == "Hello")
        );
    }
}

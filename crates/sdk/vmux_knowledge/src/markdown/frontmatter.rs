use vmux_markdown::{FrontmatterEdit, FrontmatterEditError, FrontmatterEditor, PropertyKind};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PropertyEdit {
    pub original_key: String,
    pub key: String,
    pub kind: PropertyKind,
    pub values: Vec<String>,
    pub remove: bool,
}

#[derive(Clone, Copy)]
pub struct Frontmatter<'a>(&'a str);

impl<'a> From<&'a str> for Frontmatter<'a> {
    fn from(source: &'a str) -> Self {
        Self(source)
    }
}

pub type FrontmatterApply<'a> =
    Box<dyn Fn(&PropertyEdit) -> Result<String, FrontmatterEditError> + 'a>;

impl<'a> From<Frontmatter<'a>> for FrontmatterApply<'a> {
    fn from(frontmatter: Frontmatter<'a>) -> Self {
        Box::new(move |edit| {
            String::try_from(FrontmatterEditor(
                frontmatter.0,
                &FrontmatterEdit {
                    original_key: &edit.original_key,
                    key: &edit.key,
                    kind: edit.kind,
                    values: &edit.values,
                    remove: edit.remove,
                },
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MarkdownMetadata;

    #[test]
    fn edits_frontmatter_properties_without_touching_body() {
        let text = "---\ntitle: Old\ntags:\n  - alpha\nstatus: draft\n---\n\nBody\n";
        let edited = FrontmatterApply::from(Frontmatter::from(text))(&PropertyEdit {
            original_key: "tags".into(),
            key: "tags".into(),
            kind: PropertyKind::Tags,
            values: vec!["alpha".into(), "beta".into()],
            remove: false,
        })
        .unwrap();
        let renamed = FrontmatterApply::from(Frontmatter::from(edited.as_str()))(&PropertyEdit {
            original_key: "status".into(),
            key: "stage".into(),
            kind: PropertyKind::Text,
            values: vec!["ready".into()],
            remove: false,
        })
        .unwrap();
        assert!(renamed.contains("tags:\n  - \"alpha\"\n  - \"beta\"\n"));
        assert!(renamed.contains("stage: \"ready\"\n"));
        assert!(!renamed.contains("status:"));
        assert!(renamed.ends_with("\nBody\n"));
        assert!(
            FrontmatterApply::from(Frontmatter::from(renamed.as_str()))(&PropertyEdit {
                original_key: "stage".into(),
                key: "title".into(),
                kind: PropertyKind::Text,
                values: vec!["Duplicate".into()],
                remove: false,
            })
            .is_err()
        );

        let with_link =
            FrontmatterApply::from(Frontmatter::from(renamed.as_str()))(&PropertyEdit {
                original_key: String::new(),
                key: "related".into(),
                kind: PropertyKind::Link,
                values: vec!["Roadmap".into()],
                remove: false,
            })
            .unwrap();
        let with_date =
            FrontmatterApply::from(Frontmatter::from(with_link.as_str()))(&PropertyEdit {
                original_key: String::new(),
                key: "due".into(),
                kind: PropertyKind::Date,
                values: vec!["2026-07-25".into()],
                remove: false,
            })
            .unwrap();
        let metadata = MarkdownMetadata::from(with_date.as_str());
        let related = metadata
            .properties
            .iter()
            .find(|property| property.key == "related")
            .unwrap();
        assert_eq!(related.kind, PropertyKind::Link);
        assert_eq!(related.values, ["[[Roadmap]]"]);
        let due = metadata
            .properties
            .iter()
            .find(|property| property.key == "due")
            .unwrap();
        assert_eq!(due.kind, PropertyKind::Date);
        assert_eq!(due.values, ["2026-07-25"]);
    }
}

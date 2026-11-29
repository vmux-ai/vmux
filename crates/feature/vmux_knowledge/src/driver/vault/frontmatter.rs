use vmux_api::knowledge::KnowledgePropertyKind;

use super::super::markdown::MarkdownMetadata;

#[derive(Clone, Copy)]
pub struct Frontmatter<'a>(&'a str);

impl<'a> From<&'a str> for Frontmatter<'a> {
    fn from(source: &'a str) -> Self {
        Self(source)
    }
}

impl Frontmatter<'_> {
    pub fn apply(&self, edit: &vmux_ecs::event::FilePropertyEdit) -> Result<String, String> {
        let text = self.0;
        let original = edit.original_key.trim();
        let key = edit.key.trim();
        if !edit.remove && !original.eq_ignore_ascii_case(key) && self.has_property(key) {
            return Err(format!("property already exists: {key}"));
        }
        let (start, end, present) = match vmux_markdown::FrontmatterMetadata::parse(text)
            .property_slot(original)
        {
            vmux_markdown::FrontmatterSlot::Missing => {
                if edit.remove {
                    return Ok(text.to_string());
                }
                let source = PropertySource::from(edit).render()?;
                return Ok(format!("---\n{source}---\n\n{text}"));
            }
            vmux_markdown::FrontmatterSlot::Uneditable => {
                return Err("frontmatter format does not support inline property edits".to_string());
            }
            vmux_markdown::FrontmatterSlot::Span {
                start,
                end,
                present,
            } => (start, end, present),
        };
        if !present && edit.remove {
            return Ok(text.to_string());
        }
        let mut output = text.to_string();
        if edit.remove {
            output.replace_range(start..end, "");
            return Ok(output);
        }
        let source = PropertySource::from(edit).render()?;
        output.replace_range(start..end, &source);
        Ok(output)
    }

    fn has_property(&self, key: &str) -> bool {
        for property in MarkdownMetadata::parse(self.0).properties {
            if property.key.eq_ignore_ascii_case(key) {
                return true;
            }
        }
        false
    }
}

struct PropertySource<'a> {
    key: &'a str,
    kind: KnowledgePropertyKind,
    values: &'a [String],
}

impl<'a> From<&'a vmux_ecs::event::FilePropertyEdit> for PropertySource<'a> {
    fn from(edit: &'a vmux_ecs::event::FilePropertyEdit) -> Self {
        Self {
            key: &edit.key,
            kind: edit.kind,
            values: &edit.values,
        }
    }
}

impl PropertySource<'_> {
    fn render(&self) -> Result<String, String> {
        let key = self.key.trim();
        if key.is_empty()
            || key.len() > 100
            || key.contains([':', '\r', '\n'])
            || key.starts_with(['-', '#'])
        {
            return Err("property name is invalid".to_string());
        }
        let clean = self.clean_values();
        match self.kind {
            KnowledgePropertyKind::Tags | KnowledgePropertyKind::List => {
                if clean.is_empty() {
                    return Ok(format!("{key}: []\n"));
                }
                let mut source = format!("{key}:\n");
                for value in &clean {
                    source.push_str(&format!("  - {}\n", Self::quote(value)));
                }
                Ok(source)
            }
            KnowledgePropertyKind::Checkbox => {
                let checked = clean
                    .first()
                    .is_some_and(|value| value.eq_ignore_ascii_case("true"));
                Ok(format!("{key}: {checked}\n"))
            }
            KnowledgePropertyKind::Number => {
                let value = clean.first().map(String::as_str).unwrap_or("0");
                if value.parse::<f64>().is_err() {
                    return Err("number property requires a valid number".to_string());
                }
                Ok(format!("{key}: {value}\n"))
            }
            KnowledgePropertyKind::Link => {
                let value = clean.first().cloned().unwrap_or_default();
                let value =
                    if value.is_empty() || (value.starts_with("[[") && value.ends_with("]]")) {
                        value
                    } else {
                        format!("[[{value}]]")
                    };
                Ok(format!("{key}: {}\n", Self::quote(&value)))
            }
            KnowledgePropertyKind::Date | KnowledgePropertyKind::Text => {
                let value = clean.first().map(String::as_str).unwrap_or_default();
                Ok(format!("{key}: {}\n", Self::quote(value)))
            }
        }
    }

    fn quote(value: &str) -> String {
        let escaped = value
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace(['\r', '\n'], " ");
        format!("\"{escaped}\"")
    }

    fn clean_values(&self) -> Vec<String> {
        let mut clean = Vec::new();
        for value in self.values {
            let value = value.trim().replace(['\r', '\n'], " ");
            if !value.is_empty() {
                clean.push(value);
            }
        }
        clean
    }
}

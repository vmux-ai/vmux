use vmux_contract::event::{
    ConfigFieldEntry, ConfigFieldValue, ConfigObjectCard, ConfigPathSegment, ConfigSection,
};

use super::codec::ConfigNode;

pub(super) struct SectionProjector<'a>(pub(super) &'a ConfigNode);

impl SectionProjector<'_> {
    pub(super) fn sections(self) -> Vec<ConfigSection> {
        let ConfigNode::Map(entries) = self.0 else {
            return Vec::new();
        };
        let mut general_fields = Vec::new();
        let mut sections = Vec::new();
        for (key, value) in entries {
            let path = vec![ConfigPathSegment::Key(key.clone())];
            match value {
                ConfigNode::Map(nested) => {
                    let mut fields = Vec::new();
                    FieldCollector(nested).collect(&path, "", &mut fields);
                    sections.push(ConfigSection {
                        id: key.clone(),
                        title: HumanKey(key).format(),
                        path,
                        fields,
                        items: Vec::new(),
                    });
                }
                ConfigNode::Seq(items) if items.iter().any(|n| matches!(n, ConfigNode::Map(_))) => {
                    let cards = items
                        .iter()
                        .enumerate()
                        .filter_map(|(index, item)| {
                            let ConfigNode::Map(map) = item else {
                                return None;
                            };
                            let mut card_path = path.clone();
                            card_path.push(ConfigPathSegment::Index(index));
                            let mut fields = Vec::new();
                            FieldCollector(map).collect(&card_path, "", &mut fields);
                            let (title, subtitle) = CardSummary(map).resolve(index);
                            Some(ConfigObjectCard {
                                index,
                                title,
                                subtitle,
                                path: card_path,
                                fields,
                            })
                        })
                        .collect();
                    sections.push(ConfigSection {
                        id: key.clone(),
                        title: HumanKey(key).format(),
                        path,
                        fields: Vec::new(),
                        items: cards,
                    });
                }
                other => {
                    if let Ok(field) = ConfigFieldEntry::try_from(ScalarField {
                        key,
                        path,
                        node: other,
                    }) {
                        general_fields.push(field);
                    }
                }
            }
        }
        if !general_fields.is_empty() {
            sections.insert(
                0,
                ConfigSection {
                    id: "general".to_string(),
                    title: "General".to_string(),
                    path: Vec::new(),
                    fields: general_fields,
                    items: Vec::new(),
                },
            );
        }
        sections
    }
}

struct FieldCollector<'a>(&'a [(String, ConfigNode)]);

impl FieldCollector<'_> {
    fn collect(self, base: &[ConfigPathSegment], prefix: &str, out: &mut Vec<ConfigFieldEntry>) {
        for (key, value) in self.0 {
            let mut path = base.to_vec();
            path.push(ConfigPathSegment::Key(key.clone()));
            let label = if prefix.is_empty() {
                key.clone()
            } else {
                format!("{prefix}.{key}")
            };
            match value {
                ConfigNode::Map(nested) => Self(nested).collect(&path, &label, out),
                other => {
                    if let Ok(field) = ConfigFieldEntry::try_from(ScalarField {
                        key: &label,
                        path,
                        node: other,
                    }) {
                        out.push(field);
                    }
                }
            }
        }
    }
}

struct ScalarField<'a> {
    key: &'a str,
    path: Vec<ConfigPathSegment>,
    node: &'a ConfigNode,
}

impl TryFrom<ScalarField<'_>> for ConfigFieldEntry {
    type Error = ();

    fn try_from(field: ScalarField<'_>) -> Result<Self, Self::Error> {
        let value = match field.node {
            ConfigNode::Bool(b) => ConfigFieldValue::Bool(*b),
            ConfigNode::Int(i) => ConfigFieldValue::Integer(*i),
            ConfigNode::Float(f) => ConfigFieldValue::Float(f.clone()),
            ConfigNode::Null => ConfigFieldValue::Null,
            ConfigNode::Str(s) => {
                let lower = field.key.to_ascii_lowercase();
                if s.contains('\n')
                    || s.len() > 72
                    || lower.ends_with("prompt")
                    || lower.ends_with("description")
                    || lower.ends_with("lead")
                {
                    ConfigFieldValue::Multiline(s.clone())
                } else {
                    ConfigFieldValue::Text(s.clone())
                }
            }
            ConfigNode::Seq(items) => {
                let mut strings = Vec::with_capacity(items.len());
                for item in items {
                    match item {
                        ConfigNode::Str(s) => strings.push(s.clone()),
                        ConfigNode::Int(i) => strings.push(i.to_string()),
                        ConfigNode::Bool(b) => strings.push(b.to_string()),
                        _ => return Err(()),
                    }
                }
                ConfigFieldValue::StringList(strings)
            }
            ConfigNode::Map(_) => return Err(()),
        };
        Ok(ConfigFieldEntry {
            key: field.key.to_string(),
            path: field.path,
            value,
        })
    }
}

struct CardSummary<'a>(&'a [(String, ConfigNode)]);

impl CardSummary<'_> {
    fn resolve(self, index: usize) -> (String, String) {
        let find_str = |candidates: &[&str]| {
            for candidate in candidates {
                if let Some((_, ConfigNode::Str(s))) = self.0.iter().find(|(k, _)| k == candidate)
                    && !s.trim().is_empty()
                {
                    return Some(s.clone());
                }
            }
            None
        };
        let title = find_str(&["title", "label", "name", "id", "slug"])
            .unwrap_or_else(|| format!("Item {}", index + 1));
        let subtitle =
            find_str(&["url", "slash", "group", "id", "slug", "description"]).unwrap_or_default();
        let subtitle = if subtitle == title {
            String::new()
        } else {
            subtitle
        };
        (title, subtitle)
    }
}

struct HumanKey<'a>(&'a str);

impl HumanKey<'_> {
    fn format(self) -> String {
        self.0
            .split(['_', '-'])
            .filter(|part| !part.is_empty())
            .map(|part| {
                let mut chars = part.chars();
                match chars.next() {
                    Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}

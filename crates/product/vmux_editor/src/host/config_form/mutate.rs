use vmux_contract::event::{ConfigEditOp, ConfigPathSegment, FileConfigEdit};

use super::codec::ConfigNode;

pub(crate) struct ConfigMutator<'a>(pub(crate) &'a mut ConfigNode, pub(crate) &'a FileConfigEdit);

struct ResolvedNode<'a>(Option<&'a mut ConfigNode>);

impl<'a> From<(&'a mut ConfigNode, &[ConfigPathSegment])> for ResolvedNode<'a> {
    fn from((mut current, path): (&'a mut ConfigNode, &[ConfigPathSegment])) -> Self {
        for segment in path {
            current = match (current, segment) {
                (ConfigNode::Map(entries), ConfigPathSegment::Key(key)) => {
                    let Some((_, v)) = entries.iter_mut().find(|(k, _)| k == key) else {
                        return Self(None);
                    };
                    v
                }
                (ConfigNode::Seq(items), ConfigPathSegment::Index(idx)) => {
                    let Some(item) = items.get_mut(*idx) else {
                        return Self(None);
                    };
                    item
                }
                _ => return Self(None),
            };
        }
        Self(Some(current))
    }
}

impl TryFrom<ConfigMutator<'_>> for () {
    type Error = String;

    fn try_from(mutator: ConfigMutator<'_>) -> Result<Self, Self::Error> {
        let edit = mutator.1;
        let target = ResolvedNode::from((mutator.0, edit.path.as_slice()))
            .0
            .ok_or_else(|| "target config field path not found".to_string())?;
        match &edit.op {
            ConfigEditOp::SetBool(value) => *target = ConfigNode::Bool(*value),
            ConfigEditOp::SetText(text) => *target = ConfigNode::Str(text.clone()),
            ConfigEditOp::SetNumber(raw) => {
                let trimmed = raw.trim();
                if let Ok(int_val) = trimmed.parse::<i64>() {
                    *target = ConfigNode::Int(int_val);
                } else if trimmed.parse::<f64>().is_ok() {
                    *target = ConfigNode::Float(trimmed.to_string());
                } else {
                    return Err(format!("invalid numeric value '{trimmed}'"));
                }
            }
            ConfigEditOp::AddListItem(item) => {
                let cleaned = item.trim();
                if cleaned.is_empty() {
                    return Ok(());
                }
                let ConfigNode::Seq(list) = target else {
                    return Err("target field is not a list".to_string());
                };
                if !list
                    .iter()
                    .any(|existing| matches!(existing, ConfigNode::Str(s) if s == cleaned))
                {
                    list.push(ConfigNode::Str(cleaned.to_string()));
                }
            }
            ConfigEditOp::RemoveListItem(index) => {
                let ConfigNode::Seq(list) = target else {
                    return Err("target field is not a list".to_string());
                };
                if *index < list.len() {
                    list.remove(*index);
                }
            }
            ConfigEditOp::DuplicateLastItem => {
                let ConfigNode::Seq(list) = target else {
                    return Err("target section is not an item list".to_string());
                };
                let next = list.last().cloned().unwrap_or_else(|| {
                    ConfigNode::Map(vec![("name".into(), ConfigNode::Str(String::new()))])
                });
                list.push(next);
            }
            ConfigEditOp::RemoveItem(index) => {
                let ConfigNode::Seq(list) = target else {
                    return Err("target section is not an item list".to_string());
                };
                if *index < list.len() {
                    list.remove(*index);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use vmux_contract::event::{ConfigFormat, FileConfigEvent};

    use super::*;
    use crate::host::config_form::ConfigFormatCodec;
    use crate::host::config_form::codec::ParsedConfig;
    use crate::host::config_form::project::SectionProjector;

    #[test]
    fn roundtrips_ron_toml_json_and_yaml_edits() {
        let ron_src = "#![enable(implicit_some)]\n(\n    id: \"button\",\n    enabled: true,\n    tags: [\"ui\", \"sdk\"],\n)\n";
        let ParsedConfig { header, mut node } =
            ParsedConfig::try_from((ConfigFormat::Ron, ron_src)).unwrap();
        assert_eq!(header.as_deref(), Some("#![enable(implicit_some)]"));
        <()>::try_from(ConfigMutator(
            &mut node,
            &FileConfigEdit {
                path: vec![ConfigPathSegment::Key("enabled".into())],
                op: ConfigEditOp::SetBool(false),
            },
        ))
        .unwrap();
        <()>::try_from(ConfigMutator(
            &mut node,
            &FileConfigEdit {
                path: vec![ConfigPathSegment::Key("tags".into())],
                op: ConfigEditOp::AddListItem("design-system".into()),
            },
        ))
        .unwrap();
        let out_ron = String::try_from(ConfigFormatCodec {
            format: ConfigFormat::Ron,
            header: header.as_deref(),
            node: &node,
        })
        .unwrap();
        assert!(out_ron.starts_with("#![enable(implicit_some)]"));
        assert!(out_ron.contains("design-system"));

        let toml_src = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\npublish = false\n";
        let ParsedConfig {
            node: mut toml_node,
            ..
        } = ParsedConfig::try_from((ConfigFormat::Toml, toml_src)).unwrap();
        <()>::try_from(ConfigMutator(
            &mut toml_node,
            &FileConfigEdit {
                path: vec![
                    ConfigPathSegment::Key("package".into()),
                    ConfigPathSegment::Key("publish".into()),
                ],
                op: ConfigEditOp::SetBool(true),
            },
        ))
        .unwrap();
        let out_toml = String::try_from(ConfigFormatCodec {
            format: ConfigFormat::Toml,
            header: None,
            node: &toml_node,
        })
        .unwrap();
        assert!(out_toml.contains("publish = true"));

        let json_src = "{\"name\":\"vmux\",\"private\":true,\"keywords\":[\"rust\"]}";
        let ParsedConfig {
            node: mut json_node,
            ..
        } = ParsedConfig::try_from((ConfigFormat::Json, json_src)).unwrap();
        let projected = FileConfigEvent::from(SectionProjector {
            format: ConfigFormat::Json,
            revision: 1,
            root: &json_node,
        });
        assert_eq!(projected.sections.len(), 1);
        <()>::try_from(ConfigMutator(
            &mut json_node,
            &FileConfigEdit {
                path: vec![ConfigPathSegment::Key("name".into())],
                op: ConfigEditOp::SetText("vmux-ui".into()),
            },
        ))
        .unwrap();
        let out_json = String::try_from(ConfigFormatCodec {
            format: ConfigFormat::Json,
            header: None,
            node: &json_node,
        })
        .unwrap();
        assert!(out_json.contains("\"vmux-ui\""));

        let yaml_src = "service: pulse-api\nreplicas: 2\n";
        let ParsedConfig {
            node: mut yaml_node,
            ..
        } = ParsedConfig::try_from((ConfigFormat::Yaml, yaml_src)).unwrap();
        <()>::try_from(ConfigMutator(
            &mut yaml_node,
            &FileConfigEdit {
                path: vec![ConfigPathSegment::Key("replicas".into())],
                op: ConfigEditOp::SetNumber("4".into()),
            },
        ))
        .unwrap();
        let out_yaml = String::try_from(ConfigFormatCodec {
            format: ConfigFormat::Yaml,
            header: None,
            node: &yaml_node,
        })
        .unwrap();
        assert!(out_yaml.contains("replicas: 4"));
    }
}

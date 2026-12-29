use vmux_contract::event::{ConfigEditOp, ConfigPathSegment, FileConfigEdit};

use super::codec::ConfigNode;

pub(crate) struct ConfigMutator<'a>(pub(crate) &'a mut ConfigNode);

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

impl ConfigMutator<'_> {
    pub(crate) fn apply(self, edit: &FileConfigEdit) -> Result<(), String> {
        let target = ResolvedNode::from((self.0, edit.path.as_slice()))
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
    use vmux_contract::event::ConfigFormat;

    use super::*;
    use crate::host::config_form::ConfigFormatCodec;

    #[test]
    fn roundtrips_ron_toml_json_and_yaml_edits() {
        let ron_src = "#![enable(implicit_some)]\n(\n    id: \"button\",\n    enabled: true,\n    tags: [\"ui\", \"sdk\"],\n)\n";
        let (header, mut node) = ConfigFormatCodec(ConfigFormat::Ron).parse(ron_src).unwrap();
        assert_eq!(header.as_deref(), Some("#![enable(implicit_some)]"));
        ConfigMutator(&mut node)
            .apply(&FileConfigEdit {
                path: vec![ConfigPathSegment::Key("enabled".into())],
                op: ConfigEditOp::SetBool(false),
            })
            .unwrap();
        ConfigMutator(&mut node)
            .apply(&FileConfigEdit {
                path: vec![ConfigPathSegment::Key("tags".into())],
                op: ConfigEditOp::AddListItem("design-system".into()),
            })
            .unwrap();
        let out_ron = ConfigFormatCodec(ConfigFormat::Ron)
            .serialize(header.as_deref(), &node)
            .unwrap();
        assert!(out_ron.starts_with("#![enable(implicit_some)]"));
        assert!(out_ron.contains("design-system"));

        let toml_src = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\npublish = false\n";
        let (_, mut toml_node) = ConfigFormatCodec(ConfigFormat::Toml)
            .parse(toml_src)
            .unwrap();
        ConfigMutator(&mut toml_node)
            .apply(&FileConfigEdit {
                path: vec![
                    ConfigPathSegment::Key("package".into()),
                    ConfigPathSegment::Key("publish".into()),
                ],
                op: ConfigEditOp::SetBool(true),
            })
            .unwrap();
        let out_toml = ConfigFormatCodec(ConfigFormat::Toml)
            .serialize(None, &toml_node)
            .unwrap();
        assert!(out_toml.contains("publish = true"));

        let json_src = "{\"name\":\"vmux\",\"private\":true,\"keywords\":[\"rust\"]}";
        let (_, mut json_node) = ConfigFormatCodec(ConfigFormat::Json)
            .parse(json_src)
            .unwrap();
        let projected = ConfigFormatCodec(ConfigFormat::Json).project(1, &json_node);
        assert_eq!(projected.sections.len(), 1);
        ConfigMutator(&mut json_node)
            .apply(&FileConfigEdit {
                path: vec![ConfigPathSegment::Key("name".into())],
                op: ConfigEditOp::SetText("vmux-ui".into()),
            })
            .unwrap();
        let out_json = ConfigFormatCodec(ConfigFormat::Json)
            .serialize(None, &json_node)
            .unwrap();
        assert!(out_json.contains("\"vmux-ui\""));

        let yaml_src = "service: pulse-api\nreplicas: 2\n";
        let (_, mut yaml_node) = ConfigFormatCodec(ConfigFormat::Yaml)
            .parse(yaml_src)
            .unwrap();
        ConfigMutator(&mut yaml_node)
            .apply(&FileConfigEdit {
                path: vec![ConfigPathSegment::Key("replicas".into())],
                op: ConfigEditOp::SetNumber("4".into()),
            })
            .unwrap();
        let out_yaml = ConfigFormatCodec(ConfigFormat::Yaml)
            .serialize(None, &yaml_node)
            .unwrap();
        assert!(out_yaml.contains("replicas: 4"));
    }
}

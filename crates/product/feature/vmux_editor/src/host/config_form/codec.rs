use std::path::Path;

use vmux_ecs::event::{ConfigFormat, FileConfigEvent};
use yaml_rust2::{Yaml, YamlEmitter, YamlLoader};

use super::project::SectionProjector;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ConfigNode {
    Map(Vec<(String, ConfigNode)>),
    Seq(Vec<ConfigNode>),
    Bool(bool),
    Int(i64),
    Float(String),
    Str(String),
    Null,
}

pub(crate) struct ConfigPath<'a>(pub(crate) &'a Path);

impl ConfigPath<'_> {
    pub(crate) fn format(self) -> Option<ConfigFormat> {
        let ext = self.0.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "ron" => Some(ConfigFormat::Ron),
            "toml" => Some(ConfigFormat::Toml),
            "json" => Some(ConfigFormat::Json),
            "yaml" | "yml" => Some(ConfigFormat::Yaml),
            _ => None,
        }
    }
}

pub(crate) struct ConfigFormatCodec(pub(crate) ConfigFormat);

impl ConfigFormatCodec {
    pub(crate) fn parse(self, text: &str) -> Result<(Option<String>, ConfigNode), String> {
        match self.0 {
            ConfigFormat::Ron => RonText(text).parse(),
            ConfigFormat::Toml => TomlText(text).parse().map(|node| (None, node)),
            ConfigFormat::Json => JsonText(text).parse().map(|node| (None, node)),
            ConfigFormat::Yaml => YamlText(text).parse().map(|node| (None, node)),
        }
    }

    pub(crate) fn serialize(
        self,
        header: Option<&str>,
        node: &ConfigNode,
    ) -> Result<String, String> {
        match self.0 {
            ConfigFormat::Ron => RonNode(node).serialize(header),
            ConfigFormat::Toml => TomlNode(node).serialize(),
            ConfigFormat::Json => JsonNode(node).serialize(),
            ConfigFormat::Yaml => YamlNode(node).serialize(),
        }
    }

    pub(crate) fn project(self, revision: u64, root: &ConfigNode) -> FileConfigEvent {
        let sections = SectionProjector(root).sections();
        FileConfigEvent {
            format: self.0,
            sections,
            parse_error: None,
            revision,
        }
    }
}

struct RonText<'a>(&'a str);

impl RonText<'_> {
    fn parse(self) -> Result<(Option<String>, ConfigNode), String> {
        let mut header_lines = Vec::new();
        for line in self.0.lines() {
            if line.trim_start().starts_with("#![") {
                header_lines.push(line);
            } else if !line.trim().is_empty() {
                break;
            }
        }
        let header = (!header_lines.is_empty()).then(|| header_lines.join("\n"));
        let value: ron::Value = ron::from_str(self.0).map_err(|e| e.to_string())?;
        Ok((header, RonValue(value).into_node()))
    }
}

struct RonValue(ron::Value);

impl RonValue {
    fn into_node(self) -> ConfigNode {
        match self.0 {
            ron::Value::Bool(b) => ConfigNode::Bool(b),
            ron::Value::Char(c) => ConfigNode::Str(c.to_string()),
            ron::Value::Number(n) => match n {
                ron::Number::I8(v) => ConfigNode::Int(i64::from(v)),
                ron::Number::I16(v) => ConfigNode::Int(i64::from(v)),
                ron::Number::I32(v) => ConfigNode::Int(i64::from(v)),
                ron::Number::I64(v) => ConfigNode::Int(v),
                ron::Number::U8(v) => ConfigNode::Int(i64::from(v)),
                ron::Number::U16(v) => ConfigNode::Int(i64::from(v)),
                ron::Number::U32(v) => ConfigNode::Int(i64::from(v)),
                ron::Number::U64(v) => ConfigNode::Int(v.min(i64::MAX as u64) as i64),
                ron::Number::F32(v) => ConfigNode::Float(v.0.to_string()),
                ron::Number::F64(v) => ConfigNode::Float(v.0.to_string()),
                other => ConfigNode::Str(format!("{other:?}")),
            },
            ron::Value::String(s) => ConfigNode::Str(s),
            ron::Value::Bytes(b) => ConfigNode::Str(String::from_utf8_lossy(&b).into_owned()),
            ron::Value::Option(Some(inner)) => Self(*inner).into_node(),
            ron::Value::Option(None) | ron::Value::Unit => ConfigNode::Null,
            ron::Value::Seq(items) => {
                ConfigNode::Seq(items.into_iter().map(|v| Self(v).into_node()).collect())
            }
            ron::Value::Map(map) => ConfigNode::Map(
                map.into_iter()
                    .map(|(k, v)| {
                        let key = match k {
                            ron::Value::String(s) => s,
                            other => format!("{other:?}"),
                        };
                        (key, Self(v).into_node())
                    })
                    .collect(),
            ),
        }
    }
}

#[derive(Clone, Copy)]
struct RonNode<'a>(&'a ConfigNode);

impl RonNode<'_> {
    fn to_value(self) -> ron::Value {
        match self.0 {
            ConfigNode::Bool(b) => ron::Value::Bool(*b),
            ConfigNode::Int(v) => ron::Value::Number(ron::Number::I64(*v)),
            ConfigNode::Float(s) => {
                ron::Value::Number(ron::Number::new(s.parse::<f64>().unwrap_or(0.0)))
            }
            ConfigNode::Str(s) => ron::Value::String(s.clone()),
            ConfigNode::Null => ron::Value::Option(None),
            ConfigNode::Seq(items) => {
                ron::Value::Seq(items.iter().map(|n| Self(n).to_value()).collect())
            }
            ConfigNode::Map(entries) => {
                let mut map = ron::Map::new();
                for (k, v) in entries {
                    map.insert(ron::Value::String(k.clone()), Self(v).to_value());
                }
                ron::Value::Map(map)
            }
        }
    }

    fn serialize(self, header: Option<&str>) -> Result<String, String> {
        let pretty = ron::ser::PrettyConfig::new()
            .struct_names(false)
            .indentor("    ".to_string());
        let body =
            ron::ser::to_string_pretty(&self.to_value(), pretty).map_err(|e| e.to_string())?;
        Ok(match header {
            Some(h) if !h.is_empty() => format!("{h}\n{body}\n"),
            _ => format!("{body}\n"),
        })
    }
}

struct TomlText<'a>(&'a str);

impl TomlText<'_> {
    fn parse(self) -> Result<ConfigNode, String> {
        let value: toml::Value = toml::from_str(self.0).map_err(|e| e.to_string())?;
        Ok(TomlValue(value).into_node())
    }
}

struct TomlValue(toml::Value);

impl TomlValue {
    fn into_node(self) -> ConfigNode {
        match self.0 {
            toml::Value::Boolean(b) => ConfigNode::Bool(b),
            toml::Value::Integer(i) => ConfigNode::Int(i),
            toml::Value::Float(f) => ConfigNode::Float(f.to_string()),
            toml::Value::String(s) => ConfigNode::Str(s),
            toml::Value::Datetime(d) => ConfigNode::Str(d.to_string()),
            toml::Value::Array(arr) => {
                ConfigNode::Seq(arr.into_iter().map(|v| Self(v).into_node()).collect())
            }
            toml::Value::Table(tbl) => ConfigNode::Map(
                tbl.into_iter()
                    .map(|(k, v)| (k, Self(v).into_node()))
                    .collect(),
            ),
        }
    }
}

#[derive(Clone, Copy)]
struct TomlNode<'a>(&'a ConfigNode);

impl TomlNode<'_> {
    fn to_value(self) -> toml::Value {
        match self.0 {
            ConfigNode::Bool(b) => toml::Value::Boolean(*b),
            ConfigNode::Int(i) => toml::Value::Integer(*i),
            ConfigNode::Float(s) => toml::Value::Float(s.parse::<f64>().unwrap_or(0.0)),
            ConfigNode::Str(s) => toml::Value::String(s.clone()),
            ConfigNode::Null => toml::Value::String(String::new()),
            ConfigNode::Seq(arr) => {
                toml::Value::Array(arr.iter().map(|n| Self(n).to_value()).collect())
            }
            ConfigNode::Map(entries) => {
                let mut table = toml::map::Map::new();
                for (k, v) in entries {
                    table.insert(k.clone(), Self(v).to_value());
                }
                toml::Value::Table(table)
            }
        }
    }

    fn serialize(self) -> Result<String, String> {
        toml::to_string_pretty(&self.to_value()).map_err(|e| e.to_string())
    }
}

struct JsonText<'a>(&'a str);

impl JsonText<'_> {
    fn parse(self) -> Result<ConfigNode, String> {
        let value: serde_json::Value = serde_json::from_str(self.0).map_err(|e| e.to_string())?;
        Ok(JsonValue(value).into_node())
    }
}

struct JsonValue(serde_json::Value);

impl JsonValue {
    fn into_node(self) -> ConfigNode {
        match self.0 {
            serde_json::Value::Null => ConfigNode::Null,
            serde_json::Value::Bool(b) => ConfigNode::Bool(b),
            serde_json::Value::Number(n) => n
                .as_i64()
                .map_or_else(|| ConfigNode::Float(n.to_string()), ConfigNode::Int),
            serde_json::Value::String(s) => ConfigNode::Str(s),
            serde_json::Value::Array(arr) => {
                ConfigNode::Seq(arr.into_iter().map(|v| Self(v).into_node()).collect())
            }
            serde_json::Value::Object(map) => ConfigNode::Map(
                map.into_iter()
                    .map(|(k, v)| (k, Self(v).into_node()))
                    .collect(),
            ),
        }
    }
}

#[derive(Clone, Copy)]
struct JsonNode<'a>(&'a ConfigNode);

impl JsonNode<'_> {
    fn to_value(self) -> serde_json::Value {
        match self.0 {
            ConfigNode::Null => serde_json::Value::Null,
            ConfigNode::Bool(b) => serde_json::Value::Bool(*b),
            ConfigNode::Int(i) => serde_json::Value::Number((*i).into()),
            ConfigNode::Float(s) => s
                .parse::<f64>()
                .ok()
                .and_then(serde_json::Number::from_f64)
                .map_or_else(
                    || serde_json::Value::String(s.clone()),
                    serde_json::Value::Number,
                ),
            ConfigNode::Str(s) => serde_json::Value::String(s.clone()),
            ConfigNode::Seq(arr) => {
                serde_json::Value::Array(arr.iter().map(|n| Self(n).to_value()).collect())
            }
            ConfigNode::Map(entries) => {
                let mut map = serde_json::Map::new();
                for (k, v) in entries {
                    map.insert(k.clone(), Self(v).to_value());
                }
                serde_json::Value::Object(map)
            }
        }
    }

    fn serialize(self) -> Result<String, String> {
        let mut out = serde_json::to_string_pretty(&self.to_value()).map_err(|e| e.to_string())?;
        out.push('\n');
        Ok(out)
    }
}

struct YamlText<'a>(&'a str);

impl YamlText<'_> {
    fn parse(self) -> Result<ConfigNode, String> {
        let docs = YamlLoader::load_from_str(self.0).map_err(|e| e.to_string())?;
        Ok(docs
            .into_iter()
            .next()
            .map_or_else(|| ConfigNode::Map(Vec::new()), |y| YamlValue(y).into_node()))
    }
}

struct YamlValue(Yaml);

impl YamlValue {
    fn into_node(self) -> ConfigNode {
        match self.0 {
            Yaml::Boolean(b) => ConfigNode::Bool(b),
            Yaml::Integer(i) => ConfigNode::Int(i),
            Yaml::Real(s) => ConfigNode::Float(s),
            Yaml::String(s) => ConfigNode::Str(s),
            Yaml::Array(arr) => {
                ConfigNode::Seq(arr.into_iter().map(|v| Self(v).into_node()).collect())
            }
            Yaml::Hash(map) => ConfigNode::Map(
                map.into_iter()
                    .map(|(k, v)| {
                        let key = match k {
                            Yaml::String(s) => s,
                            Yaml::Integer(i) => i.to_string(),
                            Yaml::Boolean(b) => b.to_string(),
                            other => format!("{other:?}"),
                        };
                        (key, Self(v).into_node())
                    })
                    .collect(),
            ),
            Yaml::Null | Yaml::BadValue | Yaml::Alias(_) => ConfigNode::Null,
        }
    }
}

#[derive(Clone, Copy)]
struct YamlNode<'a>(&'a ConfigNode);

impl YamlNode<'_> {
    fn to_yaml(self) -> Yaml {
        match self.0 {
            ConfigNode::Bool(b) => Yaml::Boolean(*b),
            ConfigNode::Int(i) => Yaml::Integer(*i),
            ConfigNode::Float(s) => Yaml::Real(s.clone()),
            ConfigNode::Str(s) => Yaml::String(s.clone()),
            ConfigNode::Null => Yaml::Null,
            ConfigNode::Seq(arr) => Yaml::Array(arr.iter().map(|n| Self(n).to_yaml()).collect()),
            ConfigNode::Map(entries) => {
                let mut hash = yaml_rust2::yaml::Hash::new();
                for (k, v) in entries {
                    hash.insert(Yaml::String(k.clone()), Self(v).to_yaml());
                }
                Yaml::Hash(hash)
            }
        }
    }

    fn serialize(self) -> Result<String, String> {
        let mut out = String::new();
        YamlEmitter::new(&mut out)
            .dump(&self.to_yaml())
            .map_err(|e| format!("{e:?}"))?;
        let trimmed = out.strip_prefix("---\n").unwrap_or(&out).to_string();
        Ok(format!("{trimmed}\n"))
    }
}

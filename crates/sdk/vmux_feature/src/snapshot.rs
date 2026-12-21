use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
#[cfg(any(feature = "ecs", test))]
use sha2::{Digest, Sha256};

use crate::flag::{Configuration, LegacyBoolean, ValidConfiguration};

#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    pub schema_version: u32,
    pub environment: String,
    pub revision: u64,
    pub issued_at: u64,
    pub valid_until: u64,
    pub flags: BTreeMap<String, Configuration>,
}

impl Document {
    #[cfg(any(feature = "ecs", test))]
    pub(crate) fn fingerprint(&self) -> [u8; 32] {
        let mut digest = Sha256::new();
        for (key, configuration) in &self.flags {
            digest.update((key.len() as u64).to_be_bytes());
            digest.update(key.as_bytes());
            let value = serde_json::to_value(configuration).expect("validated flag configuration");
            Self::hash_json(&value, &mut digest);
        }
        digest.finalize().into()
    }

    #[cfg(any(feature = "ecs", test))]
    fn hash_json(value: &serde_json::Value, digest: &mut Sha256) {
        match value {
            serde_json::Value::Null => digest.update([0]),
            serde_json::Value::Bool(value) => digest.update([1, u8::from(*value)]),
            serde_json::Value::Number(value) => {
                let value = value.to_string();
                digest.update([2]);
                digest.update((value.len() as u64).to_be_bytes());
                digest.update(value.as_bytes());
            }
            serde_json::Value::String(value) => {
                digest.update([3]);
                digest.update((value.len() as u64).to_be_bytes());
                digest.update(value.as_bytes());
            }
            serde_json::Value::Array(values) => {
                digest.update([4]);
                digest.update((values.len() as u64).to_be_bytes());
                for value in values {
                    Self::hash_json(value, digest);
                }
            }
            serde_json::Value::Object(values) => {
                let mut entries = values.iter().collect::<Vec<_>>();
                entries.sort_by_key(|(left, _)| *left);
                digest.update([5]);
                digest.update((entries.len() as u64).to_be_bytes());
                for (key, value) in entries {
                    digest.update((key.len() as u64).to_be_bytes());
                    digest.update(key.as_bytes());
                    Self::hash_json(value, digest);
                }
            }
        }
    }

    pub fn is_valid(&self, environment: &str, now: u64) -> bool {
        if now == 0
            || self.environment.is_empty()
            || self.environment.len() > 64
            || !matches!(self.schema_version, 1 | 2)
            || self.environment != environment
            || self.revision == 0
            || self.issued_at > now
            || self.valid_until <= now
            || self.valid_until <= self.issued_at
            || self.valid_until - self.issued_at > 3600
            || self.flags.len() > 128
        {
            return false;
        }
        for (key, configuration) in &self.flags {
            if key.is_empty()
                || key.len() > 128
                || !key.bytes().all(|byte| {
                    byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"._-".contains(&byte)
                })
            {
                return false;
            }
            if ValidConfiguration::try_from(configuration).is_err()
                || self.schema_version == 1 && LegacyBoolean::try_from(configuration).is_err()
            {
                return false;
            }
        }
        true
    }
}

impl TryFrom<&[u8]> for Document {
    type Error = String;

    fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
        if bytes.len() > 65536 {
            return Err("feature snapshot exceeds 64 KiB".into());
        }
        let document: Self = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
        if document.flags.len() > 128 {
            return Err("too many feature flags".into());
        }
        Ok(document)
    }
}

impl Serialize for Document {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let wire = WireDocument::new(self).map_err(serde::ser::Error::custom)?;
        wire.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Document {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::try_from(WireDocument::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

impl TryFrom<WireDocument> for Document {
    type Error = String;

    fn try_from(wire: WireDocument) -> Result<Self, Self::Error> {
        if !matches!(wire.schema_version, 1 | 2) {
            return Err("unsupported feature snapshot schema".into());
        }
        let mut flags = BTreeMap::new();
        for (key, value) in wire.flags {
            let configuration = Configuration::try_from((wire.schema_version, value))?;
            flags.insert(key, configuration);
        }
        Ok(Self {
            schema_version: wire.schema_version,
            environment: wire.environment,
            revision: wire.revision,
            issued_at: wire.issued_at,
            valid_until: wire.valid_until,
            flags,
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WireDocument {
    schema_version: u32,
    environment: String,
    revision: u64,
    issued_at: u64,
    valid_until: u64,
    #[serde(deserialize_with = "crate::serde_map::UniqueMap::deserialize")]
    flags: BTreeMap<String, WireFlag>,
}

impl WireDocument {
    fn new(document: &Document) -> Result<Self, String> {
        let mut flags = BTreeMap::new();
        for (key, configuration) in &document.flags {
            let flag = match document.schema_version {
                1 => WireFlag::Boolean(
                    LegacyBoolean::try_from(configuration)
                        .map_err(|_| "typed flag cannot use snapshot schema 1")?
                        .0,
                ),
                2 => WireFlag::Typed(configuration.clone()),
                _ => return Err("unsupported feature snapshot schema".into()),
            };
            flags.insert(key.clone(), flag);
        }
        Ok(Self {
            schema_version: document.schema_version,
            environment: document.environment.clone(),
            revision: document.revision,
            issued_at: document.issued_at,
            valid_until: document.valid_until,
            flags,
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum WireFlag {
    Boolean(bool),
    Typed(Configuration),
}

impl TryFrom<(u32, WireFlag)> for Configuration {
    type Error = String;

    fn try_from((schema, value): (u32, WireFlag)) -> Result<Self, Self::Error> {
        let configuration = match (schema, value) {
            (1, WireFlag::Boolean(value)) => Self::boolean(value),
            (2, WireFlag::Typed(configuration)) => configuration,
            _ => return Err("flag value does not match its wire schema".into()),
        };
        ValidConfiguration::try_from(&configuration)?;
        Ok(configuration)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_and_typed_boolean_snapshots_share_one_configuration_and_fingerprint() {
        let legacy = r#"{"schema_version":1,"environment":"production","revision":1,"issued_at":1000,"valid_until":1100,"flags":{"account.cloud":true}}"#;
        let typed = r#"{"schema_version":2,"environment":"production","revision":1,"issued_at":1000,"valid_until":1100,"flags":{"account.cloud":{"value":{"Boolean":true}}}}"#;
        let first = Document::try_from(legacy.as_bytes()).unwrap();
        let second = Document::try_from(typed.as_bytes()).unwrap();
        assert_eq!(first.flags, second.flags);
        assert_eq!(first.fingerprint(), second.fingerprint());
        assert!(first.is_valid("production", 1000));
        assert!(second.is_valid("production", 1000));
        let roundtrip = serde_json::to_value(&first).unwrap();
        assert_eq!(
            roundtrip,
            serde_json::from_str::<serde_json::Value>(legacy).unwrap()
        );
        for invalid in [
            legacy.replace("\"schema_version\":1", "\"schema_version\":2"),
            typed.replace("\"schema_version\":2", "\"schema_version\":1"),
        ] {
            assert!(Document::try_from(invalid.as_bytes()).is_err());
        }
    }

    #[test]
    fn typed_snapshot_values_survive_roundtrip_and_keep_rule_order() {
        let source = r#"{
            "schema_version":2,"environment":"development","revision":7,"issued_at":1000,"valid_until":1100,
            "flags":{
                "a.boolean":{"value":{"Boolean":false}},
                "b.string":{"value":{"String":"default"},"rules":[
                    {"value":{"String":"first"},"variant":"one"},
                    {"value":{"String":"second"},"variant":"two"}
                ]},
                "c.integer":{"value":{"Integer":9223372036854775807}},
                "d.float":{"value":{"Float":1.25}},
                "e.json":{"value":{"Json":{"nested":[true,"value",1]}}}
            }
        }"#;
        let document = Document::try_from(source.as_bytes()).unwrap();
        assert!(document.is_valid("development", 1000));
        let bytes = serde_json::to_vec(&document).unwrap();
        let restored = Document::try_from(bytes.as_slice()).unwrap();
        assert_eq!(restored, document);
        assert_eq!(restored.fingerprint(), document.fingerprint());
        let encoded: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            encoded["flags"]["c.integer"]["value"]["Integer"].as_i64(),
            Some(i64::MAX)
        );
        let mut changed = document.clone();
        changed.flags.get_mut("b.string").unwrap().rules.reverse();
        assert_ne!(changed.fingerprint(), document.fingerprint());
    }

    #[test]
    fn schema_two_refuses_duplicate_keys_invalid_rules_and_unknown_fields() {
        let valid = r#"{"schema_version":2,"environment":"development","revision":7,"issued_at":1000,"valid_until":1100,"flags":{"remote.live":{"value":{"Boolean":false}}}}"#;
        for invalid in [
            valid.replace("\"remote.live\":{\"value\":{\"Boolean\":false}}", "\"remote.live\":{\"value\":{\"Boolean\":false}},\"remote.live\":{\"value\":{\"Boolean\":true}}"),
            valid.replace("\"Boolean\":false", "\"Boolean\":\"false\""),
            valid.replace("\"value\":{\"Boolean\":false}", "\"value\":{\"Boolean\":false},\"unknown\":true"),
            valid.replace("\"value\":{\"Boolean\":false}", "\"value\":{\"Boolean\":false},\"rules\":[{\"value\":{\"String\":\"on\"}}]"),
        ] {
            assert!(Document::try_from(invalid.as_bytes()).is_err());
        }
    }

    #[test]
    fn ambiguous_or_coerced_wire_values_are_rejected() {
        for flags in [
            r#"{"account.cloud":false,"account.cloud":true}"#,
            r#"{"account.cloud":"true"}"#,
            r#"{"account.cloud":1}"#,
        ] {
            let body = format!(
                r#"{{"schema_version":1,"environment":"production","revision":1,"issued_at":1000,"valid_until":1100,"flags":{flags}}}"#
            );
            assert!(Document::try_from(body.as_bytes()).is_err());
        }
    }

    #[test]
    fn unsupported_expired_or_unbounded_documents_never_become_valid() {
        let source = r#"{"schema_version":1,"environment":"production","revision":1,"issued_at":1000,"valid_until":1100,"flags":{"account.cloud":true}}"#;
        let document = Document::try_from(source.as_bytes()).unwrap();
        assert!(document.is_valid("production", 1000));
        assert!(!document.is_valid("staging", 1000));
        assert!(!document.is_valid("production", 1100));
        assert!(!document.is_valid("production", 999));
        for (field, value) in [("revision", 0), ("valid_until", 4601)] {
            let mut invalid: serde_json::Value = serde_json::from_str(source).unwrap();
            invalid[field] = value.into();
            let invalid =
                Document::try_from(serde_json::to_vec(&invalid).unwrap().as_slice()).unwrap();
            assert!(!invalid.is_valid("production", 1000));
        }
        assert!(Document::try_from(vec![b' '; 65537].as_slice()).is_err());
        assert!(
            Document::try_from(
                source
                    .replace("\"schema_version\":1", "\"schema_version\":3")
                    .as_bytes()
            )
            .is_err()
        );
    }
}

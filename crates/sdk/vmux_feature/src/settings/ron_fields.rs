use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use ron::value::RawValue;
use serde::Deserialize;
use serde::de::{Deserializer, MapAccess, SeqAccess, Visitor};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RawRonFields(pub BTreeMap<String, String>);

impl TryFrom<&str> for RawRonFields {
    type Error = String;

    fn try_from(source: &str) -> Result<Self, Self::Error> {
        let trimmed = source.trim();
        if trimmed.is_empty() || trimmed == "()" {
            return Ok(Self(BTreeMap::new()));
        }
        ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
            .from_str(trimmed)
            .map_err(|error| format!("RON parse failed: {error}"))
    }
}

impl<'de> Deserialize<'de> for RawRonFields {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct RawFieldsVisitor;

        impl<'de> Visitor<'de> for RawFieldsVisitor {
            type Value = RawRonFields;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a RON struct or unit")
            }

            fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(RawRonFields(BTreeMap::new()))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                if seq.next_element::<serde::de::IgnoredAny>()?.is_some() {
                    return Err(serde::de::Error::custom(
                        "expected RON struct fields, found tuple elements",
                    ));
                }
                Ok(RawRonFields(BTreeMap::new()))
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut fields = BTreeMap::new();
                while let Some((key, value)) = map.next_entry::<String, Option<Box<RawValue>>>()? {
                    if let Some(raw) = value {
                        fields.insert(key, raw.get_ron().trim().to_string());
                    }
                }
                Ok(RawRonFields(fields))
            }
        }

        deserializer.deserialize_struct("", &[], RawFieldsVisitor)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RawRonKeys(pub BTreeSet<String>);

impl TryFrom<&str> for RawRonKeys {
    type Error = String;

    fn try_from(source: &str) -> Result<Self, Self::Error> {
        let trimmed = source.trim();
        if trimmed.is_empty() || trimmed == "()" {
            return Ok(Self(BTreeSet::new()));
        }
        ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
            .from_str(trimmed)
            .map_err(|error| format!("RON keys parse failed: {error}"))
    }
}

impl<'de> Deserialize<'de> for RawRonKeys {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct RawKeysVisitor;

        impl<'de> Visitor<'de> for RawKeysVisitor {
            type Value = RawRonKeys;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a RON struct or unit")
            }

            fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(RawRonKeys(BTreeSet::new()))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                if seq.next_element::<serde::de::IgnoredAny>()?.is_some() {
                    return Err(serde::de::Error::custom(
                        "expected RON struct fields, found tuple elements",
                    ));
                }
                Ok(RawRonKeys(BTreeSet::new()))
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut keys = BTreeSet::new();
                while let Some((key, _)) = map.next_entry::<String, Box<RawValue>>()? {
                    keys.insert(key);
                }
                Ok(RawRonKeys(keys))
            }
        }

        deserializer.deserialize_struct("", &[], RawKeysVisitor)
    }
}

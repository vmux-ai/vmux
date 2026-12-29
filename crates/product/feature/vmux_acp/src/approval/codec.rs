use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hasher};
use std::str;

use ron::ser::{self, PrettyConfig};
use serde::{Deserialize, Serialize};

#[derive(Default, Deserialize, Serialize)]
pub(crate) struct Codec {
    #[serde(default)]
    by_agent: BTreeMap<String, BTreeMap<String, BTreeSet<String>>>,
}

impl Codec {
    pub(crate) const LIMIT: usize = 16 * 1024 * 1024;

    pub(crate) fn fingerprint(bytes: &[u8]) -> u64 {
        let mut hash = DefaultHasher::new();
        hash.write(bytes);
        hash.finish()
    }

    pub(crate) fn migrate_legacy_json(
        bytes: &[u8],
    ) -> Result<(Vec<(String, String, String)>, Vec<u8>), String> {
        let records = Vec::from(Self::try_from(LegacyJson(bytes))?);
        let borrowed: Vec<(&str, &str, &str)> = records
            .iter()
            .map(|(agent, scope, tool)| (agent.as_str(), scope.as_str(), tool.as_str()))
            .collect();
        let encoded = Vec::try_from(Self::from(borrowed))?;
        Ok((records, encoded))
    }
}

impl From<Codec> for Vec<(String, String, String)> {
    fn from(data: Codec) -> Self {
        let mut records = Vec::new();
        for (agent, scopes) in data.by_agent {
            for (scope, tools) in scopes {
                for tool in tools {
                    records.push((agent.clone(), scope.clone(), tool));
                }
            }
        }
        records
    }
}

impl<'a> From<Vec<(&'a str, &'a str, &'a str)>> for Codec {
    fn from(records: Vec<(&'a str, &'a str, &'a str)>) -> Self {
        let mut data = Self::default();
        for (agent, scope, tool) in records {
            data.by_agent
                .entry(agent.into())
                .or_default()
                .entry(scope.into())
                .or_default()
                .insert(tool.into());
        }
        data
    }
}

impl TryFrom<&[u8]> for Codec {
    type Error = String;

    fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
        let text = str::from_utf8(bytes).map_err(|error| error.to_string())?;
        ron::from_str(text).map_err(|error| error.to_string())
    }
}

impl TryFrom<Codec> for Vec<u8> {
    type Error = String;

    fn try_from(data: Codec) -> Result<Self, Self::Error> {
        let pretty = PrettyConfig::new()
            .struct_names(false)
            .separate_tuple_members(true);
        let mut text = ser::to_string_pretty(&data, pretty).map_err(|error| error.to_string())?;
        text.push('\n');
        let bytes = text.into_bytes();
        if bytes.len() > Codec::LIMIT {
            return Err("approval snapshot exceeds the 16 MiB decoder limit".into());
        }
        Ok(bytes)
    }
}

pub(crate) struct LegacyJson<'a>(pub(crate) &'a [u8]);

impl TryFrom<LegacyJson<'_>> for Codec {
    type Error = String;

    fn try_from(legacy: LegacyJson<'_>) -> Result<Self, Self::Error> {
        serde_json::from_slice(legacy.0).map_err(|error| error.to_string())
    }
}

pub(crate) enum Content {
    Read {
        records: Vec<(String, String, String)>,
        fingerprint: Option<u64>,
    },
    Written(u64),
}

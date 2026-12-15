use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

#[derive(Default, Deserialize, Serialize)]
pub(crate) struct Codec {
    #[serde(default)]
    by_agent: BTreeMap<String, BTreeMap<String, BTreeSet<String>>>,
}

impl Codec {
    pub(crate) const LIMIT: usize = 16 * 1024 * 1024;

    pub(crate) fn decode(bytes: &[u8]) -> Result<Vec<(String, String, String)>, String> {
        let text = std::str::from_utf8(bytes).map_err(|error| error.to_string())?;
        let data: Self = ron::from_str(text).map_err(|error| error.to_string())?;
        Ok(Self::flatten(data))
    }

    pub(crate) fn decode_legacy_json(
        bytes: &[u8],
    ) -> Result<Vec<(String, String, String)>, String> {
        let data: Self = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
        Ok(Self::flatten(data))
    }

    fn flatten(data: Self) -> Vec<(String, String, String)> {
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

    pub(crate) fn encode(records: Vec<(&str, &str, &str)>) -> Result<Vec<u8>, String> {
        let mut data = Self::default();
        for (agent, scope, tool) in records {
            data.by_agent
                .entry(agent.into())
                .or_default()
                .entry(scope.into())
                .or_default()
                .insert(tool.into());
        }
        let pretty = ron::ser::PrettyConfig::new()
            .struct_names(false)
            .separate_tuple_members(true);
        let mut text =
            ron::ser::to_string_pretty(&data, pretty).map_err(|error| error.to_string())?;
        text.push('\n');
        let bytes = text.into_bytes();
        if bytes.len() > Self::LIMIT {
            return Err("approval snapshot exceeds the 16 MiB decoder limit".into());
        }
        Ok(bytes)
    }
}

pub(crate) enum Content {
    Read {
        records: Vec<(String, String, String)>,
        fingerprint: Option<u64>,
    },
    Written(u64),
}

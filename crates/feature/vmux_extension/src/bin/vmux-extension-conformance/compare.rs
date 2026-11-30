use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::{Capture, Observation};

pub(super) fn compare_shared(baseline: &Capture, candidate: &Capture) -> Result<(), String> {
    if baseline.chromium_major != candidate.chromium_major {
        return Err(format!(
            "Chromium major mismatch: baseline={}, candidate={}",
            baseline.chromium_major, candidate.chromium_major
        ));
    }
    let baseline = normalize_observations(&baseline.observations)?;
    let candidate = normalize_observations(&candidate.observations)?;
    if baseline == candidate {
        return Ok(());
    }
    let mut differences = Vec::new();
    let keys = baseline
        .keys()
        .chain(candidate.keys())
        .collect::<BTreeSet<_>>();
    for key in keys {
        if baseline.get(key) != candidate.get(key) {
            differences.push(format!(
                "{key}: baseline={}, candidate={}",
                baseline
                    .get(key)
                    .map(Value::to_string)
                    .unwrap_or_else(|| "<missing>".into()),
                candidate
                    .get(key)
                    .map(Value::to_string)
                    .unwrap_or_else(|| "<missing>".into())
            ));
        }
    }
    Err(format!(
        "shared extension observations differ:\n{}",
        differences.join("\n")
    ))
}

fn normalize_observations(observations: &[Observation]) -> Result<BTreeMap<String, Value>, String> {
    let mut normalized = BTreeMap::new();
    for observation in observations {
        if normalized.contains_key(&observation.key) {
            return Err(format!("duplicate observation key: {}", observation.key));
        }
        let value = if observation.key == "runtime.id" {
            Value::String("<extension-id>".into())
        } else {
            normalize_value(&observation.value, &observation.key)
        };
        normalized.insert(observation.key.clone(), value);
    }
    Ok(normalized)
}

fn normalize_value(value: &Value, path: &str) -> Value {
    match value {
        Value::Array(values) => {
            if path.ends_with("tabIds") || path.ends_with("tab_ids") {
                return Value::Array(values.iter().map(|_| Value::from(0)).collect());
            }
            Value::Array(
                values
                    .iter()
                    .enumerate()
                    .map(|(index, value)| normalize_value(value, &format!("{path}[{index}]")))
                    .collect(),
            )
        }
        Value::Object(values) => {
            let tab_object = values.contains_key("url")
                && (values.contains_key("windowId") || values.contains_key("window_id"));
            Value::Object(
                values
                    .iter()
                    .map(|(key, value)| {
                        let normalized = if extension_id_key(key) {
                            Value::String("<extension-id>".into())
                        } else if timestamp_key(key) {
                            Value::String("<timestamp>".into())
                        } else if tab_id_key(key) || key == "id" && tab_object {
                            Value::from(0)
                        } else {
                            normalize_value(value, &format!("{path}.{key}"))
                        };
                        (key.clone(), normalized)
                    })
                    .collect(),
            )
        }
        _ => value.clone(),
    }
}

fn extension_id_key(key: &str) -> bool {
    matches!(key, "extension_id" | "extensionId")
}

fn tab_id_key(key: &str) -> bool {
    matches!(key, "tab_id" | "tabId")
}

fn timestamp_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    key.contains("timestamp") || key.ends_with("_at")
}

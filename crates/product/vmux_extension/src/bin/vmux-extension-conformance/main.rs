use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use serde_json::Value;

mod browser;
mod capture;
mod compare;
mod fixture;

const CHROMIUM_MAJOR: u32 = 148;
const USAGE: &str = "usage: vmux-extension-conformance capture --target <chrome|vmux> --browser <path> --output <path> | compare --baseline <path> --candidate <path>";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Observation {
    key: String,
    value: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Capture {
    target: String,
    chromium_major: u32,
    observations: Vec<Observation>,
    #[serde(default)]
    internal_observations: Vec<Observation>,
}

impl FromStr for Capture {
    type Err = String;

    fn from_str(json: &str) -> Result<Self, Self::Err> {
        serde_json::from_str(json).map_err(|error| error.to_string())
    }
}

enum ConformanceCommand {
    Capture {
        target: String,
        browser: PathBuf,
        output: PathBuf,
    },
    Compare {
        baseline: PathBuf,
        candidate: PathBuf,
    },
}

impl TryFrom<Vec<String>> for ConformanceCommand {
    type Error = String;

    fn try_from(args: Vec<String>) -> Result<Self, Self::Error> {
        let Some(command) = args.first().map(String::as_str) else {
            return Err(USAGE.into());
        };
        let rest = &args[1..];
        if !rest.len().is_multiple_of(2) {
            return Err(USAGE.into());
        }
        let mut values = BTreeMap::new();
        for pair in rest.chunks_exact(2) {
            let Some(key) = pair[0].strip_prefix("--") else {
                return Err(USAGE.into());
            };
            values.insert(key.to_string(), pair[1].clone());
        }
        match command {
            "capture" => {
                let target = values
                    .get("target")
                    .ok_or_else(|| "missing --target".to_string())?
                    .clone();
                if target != "chrome" && target != "vmux" {
                    return Err("--target must be chrome or vmux".into());
                }
                let browser = values
                    .get("browser")
                    .ok_or_else(|| "missing --browser".to_string())?;
                let output = values
                    .get("output")
                    .ok_or_else(|| "missing --output".to_string())?;
                Ok(Self::Capture {
                    target,
                    browser: browser.into(),
                    output: output.into(),
                })
            }
            "compare" => {
                let baseline = values
                    .get("baseline")
                    .ok_or_else(|| "missing --baseline".to_string())?;
                let candidate = values
                    .get("candidate")
                    .ok_or_else(|| "missing --candidate".to_string())?;
                Ok(Self::Compare {
                    baseline: baseline.into(),
                    candidate: candidate.into(),
                })
            }
            _ => Err(USAGE.into()),
        }
    }
}

fn main() {
    let extensions_root = vmux_extension::Root(PathBuf::from(".vmux/extensions"));
    let result =
        ConformanceCommand::try_from(env::args().skip(1).collect::<Vec<_>>()).and_then(|command| {
            match command {
                ConformanceCommand::Capture {
                    target,
                    browser,
                    output,
                } => {
                    let diagnostics = output.parent().unwrap_or_else(|| Path::new("."));
                    let capture =
                        capture::capture(&target, &browser, diagnostics, &extensions_root)?;
                    if let Some(parent) = output.parent() {
                        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
                    }
                    fs::write(
                        output,
                        serde_json::to_string_pretty(&capture)
                            .map_err(|error| error.to_string())?,
                    )
                    .map_err(|error| error.to_string())
                }
                ConformanceCommand::Compare {
                    baseline,
                    candidate,
                } => {
                    let baseline: Capture = fs::read_to_string(baseline)
                        .map_err(|error| error.to_string())?
                        .parse()?;
                    let candidate: Capture = fs::read_to_string(candidate)
                        .map_err(|error| error.to_string())?
                        .parse()?;
                    compare::compare_shared(&baseline, &candidate)
                }
            }
        });
    if let Err(error) = result {
        eprintln!("{error}");
        process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_extension::snapshot::GrantsCovered;
    use vmux_extension::store;

    #[test]
    fn shared_observations_match_after_normalization() {
        let chrome: Capture =
            include_str!("../../../tests/fixtures/extension_conformance/chromium-148-runtime.json")
                .parse()
                .unwrap();
        let vmux = Capture {
            target: "vmux".into(),
            chromium_major: 148,
            observations: vec![
                Observation {
                    key: "runtime.id.length".into(),
                    value: serde_json::json!(32),
                },
                Observation {
                    key: "storage.local.roundTrip".into(),
                    value: serde_json::json!("value"),
                },
                Observation {
                    key: "runtime.message.roundTrip".into(),
                    value: serde_json::json!("pong"),
                },
            ],
            internal_observations: vec![Observation {
                key: "bridge.connected".into(),
                value: serde_json::json!(true),
            }],
        };
        compare::compare_shared(&chrome, &vmux).unwrap();
    }

    #[test]
    fn normalization_ignores_only_dynamic_identity_fields() {
        let capture = |target: &str, extension_id: &str, tab_id: i64, timestamp: i64| Capture {
            target: target.into(),
            chromium_major: 148,
            observations: vec![
                Observation {
                    key: "runtime.id".into(),
                    value: serde_json::json!(extension_id),
                },
                Observation {
                    key: "tabs.snapshot".into(),
                    value: serde_json::json!([{ "id": tab_id, "windowId": 1, "url": "https://example.com/", "updated_at": timestamp }]),
                },
            ],
            internal_observations: Vec::new(),
        };
        compare::compare_shared(
            &capture("chrome", "aaaaaaaa", 10, 100),
            &capture("vmux", "bbbbbbbb", 99, 200),
        )
        .unwrap();
    }

    #[test]
    fn mismatch_reports_observation_key() {
        let baseline = Capture {
            target: "chrome".into(),
            chromium_major: 148,
            observations: vec![Observation {
                key: "runtime.message".into(),
                value: serde_json::json!("pong"),
            }],
            internal_observations: Vec::new(),
        };
        let candidate = Capture {
            target: "vmux".into(),
            chromium_major: 148,
            observations: vec![Observation {
                key: "runtime.message".into(),
                value: serde_json::json!("wrong"),
            }],
            internal_observations: Vec::new(),
        };
        assert!(
            compare::compare_shared(&baseline, &candidate)
                .unwrap_err()
                .contains("runtime.message")
        );
    }

    #[test]
    fn collector_requires_token_and_bounded_body() {
        let valid = b"POST /capture?token=secret HTTP/1.1\r\nContent-Length: 2\r\n\r\n{}";
        let body_start = capture::find_bytes(valid, b"\r\n\r\n").unwrap() + 4;
        assert_eq!(
            capture::capture_request_metadata(valid, "secret").unwrap(),
            Some((body_start, 2))
        );
        assert!(capture::capture_request_metadata(valid, "wrong").is_err());
        let oversized = format!(
            "POST /capture?token=secret HTTP/1.1\r\nContent-Length: {}\r\n\r\n",
            capture::MAX_CAPTURE_BODY_BYTES + 1
        );
        assert!(capture::capture_request_metadata(oversized.as_bytes(), "secret").is_err());
    }

    #[test]
    fn vmux_fixture_index_round_trips_profile_grants() {
        let temp = vmux_test::TempDir::new("vmux-ext-conformance").unwrap();
        let extension =
            fixture::prepare_fixture(temp.path(), "vmux", "http://127.0.0.1/capture").unwrap();
        let home = temp.path().join("home");
        let extension_id = String::from(vmux_extension::ChromeExtensionId::from(
            fixture::FIXTURE_PUBLIC_KEY,
        ));

        fixture::install_vmux_fixture(
            &home,
            &extension,
            &extension_id,
            &vmux_extension::Root(PathBuf::from(".vmux/extensions")),
        )
        .unwrap();

        let store = store::ExtensionStore::from(home.join(".vmux/extensions"));
        let index = store::Index::try_from(&store).unwrap();
        let entry = &index.entries[0];
        assert_eq!(entry.id, extension_id);
        assert!(
            entry
                .profile_enabled
                .get(fixture::CONFORMANCE_PROFILE)
                .copied()
                .unwrap_or(false)
        );
        let grants = entry
            .approved_grants
            .get(fixture::CONFORMANCE_PROFILE)
            .cloned()
            .unwrap_or_default();
        assert!(
            GrantsCovered::from((
                &grants,
                entry.permissions.as_slice(),
                entry.host_permissions.as_slice(),
            ))
            .0
        );
    }
}

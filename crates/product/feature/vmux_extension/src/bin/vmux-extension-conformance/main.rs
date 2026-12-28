use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;

use serde::{Deserialize, Serialize};
use serde_json::Value;

mod browser;
mod capture;
mod compare;
mod fixture;

const CHROMIUM_MAJOR: u32 = 148;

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

impl Capture {
    fn from_json(json: &str) -> Result<Self, String> {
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

impl ConformanceCommand {
    fn run(extensions_root: &vmux_extension::Root) -> Result<(), String> {
        match Self::parse_command(env::args().skip(1).collect())? {
            ConformanceCommand::Capture {
                target,
                browser,
                output,
            } => {
                let diagnostics = output.parent().unwrap_or_else(|| Path::new("."));
                let capture = capture::capture(&target, &browser, diagnostics, extensions_root)?;
                if let Some(parent) = output.parent() {
                    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
                }
                fs::write(
                    output,
                    serde_json::to_string_pretty(&capture).map_err(|error| error.to_string())?,
                )
                .map_err(|error| error.to_string())
            }
            ConformanceCommand::Compare {
                baseline,
                candidate,
            } => {
                let baseline = Capture::from_json(
                    &fs::read_to_string(baseline).map_err(|error| error.to_string())?,
                )?;
                let candidate = Capture::from_json(
                    &fs::read_to_string(candidate).map_err(|error| error.to_string())?,
                )?;
                compare::compare_shared(&baseline, &candidate)
            }
        }
    }

    fn parse_command(args: Vec<String>) -> Result<ConformanceCommand, String> {
        let Some(command) = args.first().map(String::as_str) else {
            return Err(Self::usage());
        };
        let values = Self::parse_flags(&args[1..])?;
        match command {
            "capture" => {
                let target = Self::required(&values, "target")?.to_string();
                if target != "chrome" && target != "vmux" {
                    return Err("--target must be chrome or vmux".into());
                }
                Ok(ConformanceCommand::Capture {
                    target,
                    browser: Self::required(&values, "browser")?.into(),
                    output: Self::required(&values, "output")?.into(),
                })
            }
            "compare" => Ok(ConformanceCommand::Compare {
                baseline: Self::required(&values, "baseline")?.into(),
                candidate: Self::required(&values, "candidate")?.into(),
            }),
            _ => Err(Self::usage()),
        }
    }

    fn parse_flags(args: &[String]) -> Result<BTreeMap<String, String>, String> {
        if !args.len().is_multiple_of(2) {
            return Err(Self::usage());
        }
        let mut values = BTreeMap::new();
        for pair in args.chunks_exact(2) {
            let Some(key) = pair[0].strip_prefix("--") else {
                return Err(Self::usage());
            };
            values.insert(key.into(), pair[1].clone());
        }
        Ok(values)
    }

    fn required<'a>(values: &'a BTreeMap<String, String>, key: &str) -> Result<&'a str, String> {
        values
            .get(key)
            .map(String::as_str)
            .ok_or_else(|| format!("missing --{key}"))
    }

    fn usage() -> String {
        "usage: vmux-extension-conformance capture --target <chrome|vmux> --browser <path> --output <path> | compare --baseline <path> --candidate <path>".into()
    }
}

fn main() {
    let extensions_root = vmux_extension::Root(PathBuf::from(".vmux/extensions"));
    if let Err(error) = ConformanceCommand::run(&extensions_root) {
        eprintln!("{error}");
        process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_extension::store;

    #[test]
    fn shared_observations_match_after_normalization() {
        let chrome = Capture::from_json(include_str!(
            "../../../tests/fixtures/extension_conformance/chromium-148-runtime.json"
        ))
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
        let temp = vmux_test::TestTempDir::new("vmux-ext-conformance").unwrap();
        let extension =
            fixture::prepare_fixture(temp.path(), "vmux", "http://127.0.0.1/capture").unwrap();
        let home = temp.path().join("home");
        let extension_id = String::from(vmux_extension::ChromeExtensionId::from_public_key(
            fixture::FIXTURE_PUBLIC_KEY,
        ));

        fixture::install_vmux_fixture(
            &home,
            &extension,
            &extension_id,
            &vmux_extension::Root(PathBuf::from(".vmux/extensions")),
        )
        .unwrap();

        let index = store::ExtensionStore::at(home.join(".vmux/extensions"))
            .load_index()
            .unwrap();
        let entry = &index.entries[0];
        assert_eq!(entry.id, extension_id);
        assert!(entry.enabled_for(fixture::CONFORMANCE_PROFILE));
        assert!(
            entry
                .grants_for(fixture::CONFORMANCE_PROFILE)
                .covers(&entry.permissions, &entry.host_permissions)
        );
    }
}

use std::collections::BTreeMap;
use std::env;
use std::ffi::OsStr;
use std::num::ParseIntError;
use std::path::PathBuf;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_ecs::Order;

use super::{EnvText, Stage};
use crate::Settings;
use crate::environment::EnvVar;

mod discovery;
mod reuse;
mod settlement;

pub(super) struct CiChecksPlugin;

impl bevy_app::Plugin for CiChecksPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            discovery::DiscoveryPlugin,
            reuse::ReusePlugin,
            settlement::SettlementPlugin,
        ))
        .configure_sets(
            Update,
            (CheckStep::Discover, CheckStep::Reuse, CheckStep::Settle)
                .chain()
                .in_set(Stage::Step),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum CheckStep {
    Discover,
    Reuse,
    Settle,
}

#[derive(Serialize, Deserialize, Clone)]
pub(super) struct MatrixRow {
    pub(super) key: String,
    pub(super) name: String,
    cache: String,
    dependencies: String,
    native: String,
    claim: String,
    reuse: String,
}
#[derive(Serialize, Deserialize, Default)]
pub(super) struct Matrix {
    pub(super) include: Vec<MatrixRow>,
}
#[derive(Component)]
pub(super) struct Profile {
    pub(super) key: String,
    pub(super) name: String,
    pub(super) paths: Vec<String>,
    pub(super) scope: String,
    pub(super) enabled: bool,
    matrix: Option<(String, String, String)>,
}
#[derive(Component, Default)]
pub(super) struct Evidence {
    pub(super) claim: String,
    pub(super) reuse: String,
    pub(super) settled: bool,
}
#[derive(Component)]
pub(super) struct ProfileOwner(pub(super) Entity);
#[derive(Component)]
#[require(Phase)]
pub(super) struct Checks {
    pub(super) base: String,
    pub(super) tree: String,
    pub(super) repository: String,
    pub(super) branch: String,
    pub(super) number: u64,
    pub(super) run_id: u64,
    pub(super) eligible: bool,
    pub(super) cursor: u32,
    pub(super) current: Option<u64>,
    pub(super) attempt: Option<u64>,
}
#[derive(Component, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    #[default]
    Tree,
    Runs,
    Candidate,
    Jobs,
    Artifacts,
    Emit,
    Printed,
}
#[derive(Component)]
pub(super) struct Candidate {
    pub(super) id: u64,
    pub(super) attempt: u64,
}
#[derive(Component)]
pub(super) struct CandidateOwner(pub(super) Entity);

impl TryFrom<&Settings> for Checks {
    type Error = String;

    fn try_from(settings: &Settings) -> Result<Self, String> {
        let base = EnvVar::from((&settings.0, "VMUX_CHECK_BASE"))
            .0
            .and_then(OsStr::to_str)
            .unwrap_or("")
            .to_owned();
        let tree = EnvVar::from((&settings.0, "VMUX_CHECK_TREE"))
            .0
            .and_then(OsStr::to_str)
            .unwrap_or("")
            .to_owned();
        let repository = EnvText::try_from((&settings.0, "GITHUB_REPOSITORY"))?.0;
        let branch = EnvVar::from((&settings.0, "VMUX_CHECK_BRANCH"))
            .0
            .and_then(OsStr::to_str)
            .unwrap_or("")
            .to_owned();
        let number = EnvVar::from((&settings.0, "VMUX_CHECK_PR"))
            .0
            .and_then(OsStr::to_str)
            .unwrap_or("0")
            .parse::<u64>()
            .map_err(|error| error.to_string())?;
        let run_id = EnvText::try_from((&settings.0, "GITHUB_RUN_ID"))?
            .0
            .parse()
            .map_err(|error: ParseIntError| error.to_string())?;
        let source_repository = EnvVar::from((&settings.0, "VMUX_CHECK_HEAD_REPOSITORY"))
            .0
            .and_then(OsStr::to_str)
            .unwrap_or("");
        let eligible = EnvVar::from((&settings.0, "GITHUB_EVENT_NAME")).0
            == Some(OsStr::new("pull_request"))
            && source_repository == repository
            && EnvVar::from((&settings.0, "VMUX_CHECK_RELEASE")).0 != Some(OsStr::new("true"));
        if eligible
            && (!CheckSha::from(base.as_str()).0
                || !CheckSha::from(tree.as_str()).0
                || number == 0
                || branch.is_empty())
        {
            return Err("Invalid CI check provenance".into());
        }
        Ok(Self {
            base,
            tree,
            repository,
            branch,
            number,
            run_id,
            eligible,
            cursor: 0,
            current: None,
            attempt: None,
        })
    }
}

pub(super) struct CheckSha(pub(super) bool);

impl From<&str> for CheckSha {
    fn from(value: &str) -> Self {
        Self(value.len() == 40 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
    }
}

impl From<&[(&Profile, &ProfileOwner, &Evidence, &Order)]> for Matrix {
    fn from(profiles: &[(&Profile, &ProfileOwner, &Evidence, &Order)]) -> Self {
        let mut matrix = Self::default();
        for (profile, _, evidence, _) in profiles {
            if !profile.enabled {
                continue;
            }
            if let Some((cache, dependencies, native)) = &profile.matrix {
                matrix.include.push(MatrixRow {
                    key: profile.key.clone(),
                    name: profile.name.clone(),
                    cache: cache.clone(),
                    dependencies: dependencies.clone(),
                    native: native.clone(),
                    claim: evidence.claim.clone(),
                    reuse: evidence.reuse.clone(),
                });
            }
        }
        matrix
    }
}

pub(super) struct CheckProfiles(pub(super) Vec<Profile>);

impl TryFrom<&Settings> for CheckProfiles {
    type Error = String;

    fn try_from(settings: &Settings) -> Result<Self, Self::Error> {
        let inputs = match EnvVar::from((&settings.0, "VMUX_CHECK_INPUTS"))
            .0
            .and_then(OsStr::to_str)
            .filter(|value| !value.is_empty())
        {
            Some(value) => serde_json::from_str(value).map_err(|error| error.to_string())?,
            None => BTreeMap::new(),
        };
        let lint = format!(
            "{};compiler={}",
            EnvVar::from((&settings.0, "VMUX_LINT_SCOPE"))
                .0
                .and_then(OsStr::to_str)
                .unwrap_or(""),
            EnvVar::from((&settings.0, "VMUX_COMPILER_REQUIRED")).0 == Some(OsStr::new("true"))
        );
        let rust = format!(
            "{};records={}",
            EnvVar::from((&settings.0, "VMUX_TEST_SCOPE"))
                .0
                .and_then(OsStr::to_str)
                .unwrap_or(""),
            EnvVar::from((&settings.0, "VMUX_RECORDS")).0 == Some(OsStr::new("true"))
        );
        let features = format!(
            "daemon,mcp,account-local,jobs;legacy={}",
            EnvVar::from((&settings.0, "VMUX_LEGACY_DESKTOP")).0 == Some(OsStr::new("true"))
        );
        let (sdk_key, sdk_name) = super::sdk::Sdk::PROFILE;
        let specs = [
            ("lint", "Lint", "VMUX_COMPILER_REQUIRED", lint),
            ("test-rust", "Test Rust", "VMUX_RUST_REQUIRED", rust),
            (
                "test-desktop",
                "Test Desktop",
                "VMUX_DESKTOP_REQUIRED",
                "desktop-defaults".into(),
            ),
            (
                "test-features",
                "Test Features",
                "VMUX_FEATURES_REQUIRED",
                features,
            ),
            (
                "test-ecs",
                "Test ECS Composition",
                "VMUX_CODE_REQUIRED",
                "ownership+conventions".into(),
            ),
            (
                "test-tooling",
                "Test Tooling",
                "VMUX_TOOLING_REQUIRED",
                "dx+cli".into(),
            ),
            ("website", "Build Web", "", "website-release".into()),
            (sdk_key, sdk_name, "VMUX_SDK_REQUIRED", sdk_key.to_string()),
        ];
        let mut profiles = Vec::with_capacity(specs.len());
        for (key, name, flag, scope) in specs {
            profiles.push(Profile::from((settings, &inputs, key, name, flag, scope)));
        }
        for profile in &profiles {
            if profile.paths.len() > 4096
                || profile.scope.len() > 65536
                || profile
                    .paths
                    .iter()
                    .any(|path| path.is_empty() || path.len() > 4096)
            {
                return Err("CI profile exceeds input bounds".into());
            }
        }
        Ok(Self(profiles))
    }
}

impl
    From<(
        &Settings,
        &BTreeMap<String, Vec<String>>,
        &str,
        &str,
        &str,
        String,
    )> for Profile
{
    fn from(
        (settings, inputs, key, name, flag, scope): (
            &Settings,
            &BTreeMap<String, Vec<String>>,
            &str,
            &str,
            &str,
            String,
        ),
    ) -> Self {
        let mut execution = BTreeMap::new();
        for (name, env_key) in [
            ("os", "RUNNER_OS"),
            ("arch", "RUNNER_ARCH"),
            ("image", "ImageVersion"),
            ("flags", "RUSTFLAGS"),
            ("encoded", "CARGO_ENCODED_RUSTFLAGS"),
        ] {
            execution.insert(
                name,
                EnvVar::from((&settings.0, env_key))
                    .0
                    .and_then(OsStr::to_str)
                    .unwrap_or(""),
            );
        }
        let matrix = match key {
            "test-rust" => Some(("test", "test", "true")),
            "test-framework" => Some(("framework", "test", "true")),
            "test-desktop" => Some(("desktop", "test", "true")),
            "test-features" => Some(("headless", "test", "true")),
            "test-ecs" => Some(("ecs", "lint", "false")),
            "test-tooling" => Some(("tooling", "lint", "false")),
            _ => None,
        };
        Self {
            key: key.into(),
            name: name.into(),
            paths: ResolvedProfilePaths::from((settings, inputs, key)).0,
            scope: format!(
                "{};{scope}",
                serde_json::to_string(&execution).unwrap_or_else(|_| "{}".into())
            ),
            enabled: key == "website"
                || EnvVar::from((&settings.0, "VMUX_CODE_REQUIRED")).0 == Some(OsStr::new("true"))
                    && EnvVar::from((&settings.0, flag)).0 == Some(OsStr::new("true")),
            matrix: matrix.map(|(cache, dependencies, native)| {
                (cache.into(), dependencies.into(), native.into())
            }),
        }
    }
}

const SHARED_PROFILE_PATHS: &[&str] = &[
    ".github/**",
    ".cargo/**",
    ".gitattributes",
    ".env",
    ".env.*",
    "**/ecs-policy.ron",
    "architecture.ron",
    "cef/**",
    "packaging/**",
    "scripts/**",
    "Cargo.*",
    "rust-toolchain.toml",
    "tool-versions.env",
];

struct ResolvedProfilePaths(Vec<String>);

impl From<(&Settings, &BTreeMap<String, Vec<String>>, &str)> for ResolvedProfilePaths {
    fn from((settings, inputs, key): (&Settings, &BTreeMap<String, Vec<String>>, &str)) -> Self {
        let key = if key == "test-framework" {
            "test-sdk"
        } else {
            key
        };
        let mut paths: Vec<String> = SHARED_PROFILE_PATHS.iter().map(|p| (*p).into()).collect();
        if matches!(key, "lint" | "test-ecs") {
            paths
                .extend(["crates/**", "patches/**", "examples/**", "website/**"].map(String::from));
            if key == "test-ecs" {
                paths.extend([
                    "docs/architecture.md".into(),
                    "docs/dx/architecture.md".into(),
                ]);
            }
            return Self(paths);
        }
        if key != "website" {
            match inputs.get(key) {
                Some(values) => paths.extend(values.iter().cloned()),
                None => paths.extend(["crates/**".into(), "patches/**".into()]),
            }
        }
        if key == "test-rust"
            && EnvVar::from((&settings.0, "VMUX_RECORDS")).0 == Some(OsStr::new("true"))
        {
            match inputs.get("records") {
                Some(values) => paths.extend(values.iter().cloned()),
                None => paths.extend(["crates/**".into(), "patches/**".into()]),
            }
        }
        if matches!(key, "test-sdk" | "website") {
            let root = EnvVar::from((&settings.0, "GITHUB_WORKSPACE"))
                .0
                .map(PathBuf::from)
                .or_else(|| env::current_dir().ok());
            let bootstrap = root
                .and_then(|dir| crate::project_config::DxProjectConfig::try_from(&dir).ok())
                .map(|config| config.workspace.bootstrap_crates)
                .unwrap_or_default();
            if bootstrap.is_empty() {
                paths.push("crates/sdk/**".into());
            } else {
                for dir in bootstrap {
                    paths.push(format!("{}/**", dir.trim_end_matches('/')));
                }
            }
            if key == "test-sdk" {
                paths.push("examples/**".into());
            } else {
                paths.extend(["website/**".into(), "docs/**".into()]);
            }
        }
        Self(paths)
    }
}

#[cfg(test)]
mod tests;

#[cfg(feature = "runtime")]
use std::marker::PhantomData;
use std::path::{Path, PathBuf};

#[cfg(feature = "runtime")]
use bevy_app::prelude::{App, Plugin, Startup};
use bevy_ecs::prelude::Component;
#[cfg(feature = "runtime")]
use bevy_ecs::prelude::{Added, Commands, Entity, Query, With};
use serde::Deserialize;
#[cfg(all(test, feature = "runtime"))]
use vmux_manifest::manifest::ManifestPlugin;
#[cfg(feature = "runtime")]
use vmux_manifest::manifest::{FeatureManifest, FeatureManifestOwner};
#[cfg(test)]
use vmux_path::Executable;

#[cfg(feature = "runtime")]
#[vmux_ecs::phantom_default]
pub struct RegistryPlugin<F>(PhantomData<F>);

#[cfg(feature = "runtime")]
impl<F: Send + Sync + 'static> Plugin for RegistryPlugin<F> {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load::<F>);
    }
}

#[cfg(feature = "runtime")]
#[derive(Deserialize)]
struct FeaturePolicies {
    lsp: Registry,
}

#[derive(Component, Debug, Clone, Deserialize)]
pub struct Registry {
    servers: Vec<ServerSpec>,
    linters: Vec<LinterSpec>,
}

#[cfg(feature = "runtime")]
fn load<F: Send + Sync + 'static>(
    manifests: Query<
        (Entity, &FeatureManifest),
        (Added<FeatureManifest>, With<FeatureManifestOwner<F>>),
    >,
    mut commands: Commands,
) {
    for (entity, manifest) in &manifests {
        let policies = manifest
            .policies
            .parse::<FeaturePolicies>()
            .expect("feature manifest contains valid LSP policies");
        if let Some(policies) = policies {
            commands.entity(entity).insert(policies.lsp);
        }
    }
}

pub struct ResolvedServer(pub Option<ServerSpec>);

impl
    From<(
        &Registry,
        &str,
        &std::collections::BTreeMap<String, ServerSpec>,
    )> for ResolvedServer
{
    fn from(
        (registry, extension, overrides): (
            &Registry,
            &str,
            &std::collections::BTreeMap<String, ServerSpec>,
        ),
    ) -> Self {
        Self(overrides.get(extension).cloned().or_else(|| {
            registry
                .servers
                .iter()
                .find(|server| {
                    server
                        .extensions
                        .iter()
                        .any(|candidate| candidate == extension)
                })
                .cloned()
        }))
    }
}

pub struct ResolvedPackage<'a>(pub Option<&'a str>);

impl<'a> From<(&'a Registry, &str)> for ResolvedPackage<'a> {
    fn from((registry, extension): (&'a Registry, &str)) -> Self {
        Self(
            registry
                .servers
                .iter()
                .find(|server| {
                    server
                        .extensions
                        .iter()
                        .any(|candidate| candidate == extension)
                })
                .and_then(|server| server.package.as_deref()),
        )
    }
}

pub struct ResolvedLinter(pub Option<LinterSpec>);

impl From<(&Registry, &str)> for ResolvedLinter {
    fn from((registry, extension): (&Registry, &str)) -> Self {
        Self(
            registry
                .linters
                .iter()
                .find(|linter| {
                    linter
                        .extensions
                        .iter()
                        .any(|candidate| candidate == extension)
                })
                .cloned(),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ServerSpec {
    #[serde(default)]
    pub extensions: Vec<String>,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    pub language_id: String,
    #[serde(default)]
    pub root_markers: Vec<String>,
    #[serde(default)]
    pub package: Option<String>,
}

impl ServerSpec {
    pub fn new(
        command: String,
        args: Vec<String>,
        language_id: String,
        root_markers: Vec<String>,
    ) -> Self {
        Self {
            extensions: Vec::new(),
            command,
            args,
            language_id,
            root_markers,
            package: None,
        }
    }

    pub fn workspace_root(&self, start: &Path) -> PathBuf {
        let mut directory = Some(start);
        while let Some(path) = directory {
            for marker in &self.root_markers {
                if path.join(marker).exists() {
                    return path.to_path_buf();
                }
            }
            directory = path.parent();
        }
        start.to_path_buf()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum LintFormat {
    Ruff,
    Eslint,
    Shellcheck,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LinterSpec {
    pub extensions: Vec<String>,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    pub format: LintFormat,
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Registry {
        fn sample() -> Self {
            serde_json::from_value(serde_json::json!({
                "servers": [
                    {
                        "extensions": ["rs"],
                        "command": "rust-analyzer",
                        "args": [],
                        "language_id": "rust",
                        "root_markers": ["Cargo.toml", ".git"],
                        "package": "rust-analyzer"
                    },
                    {
                        "extensions": ["tsx"],
                        "command": "typescript-language-server",
                        "args": ["--stdio"],
                        "language_id": "typescriptreact",
                        "root_markers": ["package.json"],
                        "package": "typescript-language-server"
                    },
                    {
                        "extensions": ["go"],
                        "command": "gopls",
                        "args": [],
                        "language_id": "go",
                        "root_markers": ["go.mod"],
                        "package": "gopls"
                    }
                ],
                "linters": [
                    {
                        "extensions": ["py"],
                        "command": "ruff",
                        "args": ["check", "--output-format=json"],
                        "format": "Ruff"
                    },
                    {
                        "extensions": ["ts"],
                        "command": "eslint",
                        "args": ["--format=json"],
                        "format": "Eslint"
                    },
                    {
                        "extensions": ["sh"],
                        "command": "shellcheck",
                        "args": ["--format=json"],
                        "format": "Shellcheck"
                    }
                ]
            }))
            .unwrap()
        }
    }

    #[cfg(feature = "runtime")]
    struct OwnerFeature;

    #[cfg(feature = "runtime")]
    impl OwnerFeature {
        const SOURCE: &'static str = r#"(
            policies: Some((
                lsp: (
                    servers: [
                        (
                            extensions: ["rs"],
                            command: "rust-analyzer",
                            args: [],
                            language_id: "rust",
                            root_markers: ["Cargo.toml"],
                            package: Some("rust-analyzer"),
                        ),
                    ],
                    linters: [],
                ),
            )),
        )"#;
    }

    #[cfg(feature = "runtime")]
    struct ForeignFeature;

    #[cfg(feature = "runtime")]
    impl ForeignFeature {
        const SOURCE: &'static str = "(policies: Some((unrelated: true)))";
    }

    #[cfg(feature = "runtime")]
    #[test]
    fn load_ignores_other_feature_policies() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            ManifestPlugin::<OwnerFeature>::from_source(OwnerFeature::SOURCE),
            ManifestPlugin::<ForeignFeature>::from_source(ForeignFeature::SOURCE),
        ));
        app.add_plugins(RegistryPlugin::<OwnerFeature>::default());
        app.update();

        let registries = app
            .world_mut()
            .query::<&Registry>()
            .iter(app.world())
            .count();
        assert_eq!(registries, 1);
    }

    #[test]
    fn known_extensions_map_to_servers() {
        let registry = Registry::sample();
        let overrides = Default::default();
        assert_eq!(
            ResolvedServer::from((&registry, "rs", &overrides))
                .0
                .unwrap()
                .command,
            "rust-analyzer"
        );
        assert_eq!(
            ResolvedServer::from((&registry, "rs", &overrides))
                .0
                .unwrap()
                .language_id,
            "rust"
        );
        assert_eq!(
            ResolvedServer::from((&registry, "tsx", &overrides))
                .0
                .unwrap()
                .language_id,
            "typescriptreact"
        );
        assert!(
            ResolvedServer::from((&registry, "xyzzy", &overrides))
                .0
                .is_none()
        );
    }

    #[test]
    fn known_extensions_map_to_preferred_packages() {
        let registry = Registry::sample();
        assert_eq!(
            ResolvedPackage::from((&registry, "rs")).0,
            Some("rust-analyzer")
        );
        assert_eq!(
            ResolvedPackage::from((&registry, "tsx")).0,
            Some("typescript-language-server")
        );
        assert_eq!(ResolvedPackage::from((&registry, "go")).0, Some("gopls"));
        assert_eq!(ResolvedPackage::from((&registry, "xyzzy")).0, None);
    }

    #[test]
    fn executable_lookup_finds_a_real_binary() {
        assert!(Executable::find("cargo").is_some());
        assert!(Executable::find("definitely-not-a-real-binary-zzz").is_none());
    }

    #[test]
    fn workspace_root_finds_marker_ancestor() {
        let tmp = vmux_test::TempDir::new("vmux-lsp-registry").unwrap();
        let root = tmp.path();
        std::fs::write(root.join("Cargo.toml"), "").unwrap();
        let nested = root.join("crates").join("a").join("src");
        std::fs::create_dir_all(&nested).unwrap();
        let found = ServerSpec {
            extensions: Vec::new(),
            command: String::new(),
            args: Vec::new(),
            language_id: String::new(),
            root_markers: vec!["Cargo.toml".into(), ".git".into()],
            package: None,
        }
        .workspace_root(&nested);
        assert_eq!(found, root);
    }

    #[test]
    fn workspace_root_falls_back_to_start() {
        let tmp = vmux_test::TempDir::new("vmux-lsp-registry").unwrap();
        let start = tmp.path().join("no").join("markers");
        std::fs::create_dir_all(&start).unwrap();
        assert_eq!(
            ServerSpec {
                extensions: Vec::new(),
                command: String::new(),
                args: Vec::new(),
                language_id: String::new(),
                root_markers: vec!["Cargo.toml".into()],
                package: None,
            }
            .workspace_root(&start),
            start
        );
    }

    #[test]
    fn linters_map_by_extension() {
        let registry = Registry::sample();
        assert_eq!(
            ResolvedLinter::from((&registry, "py")).0.unwrap().command,
            "ruff"
        );
        assert_eq!(
            ResolvedLinter::from((&registry, "ts")).0.unwrap().format,
            LintFormat::Eslint
        );
        assert_eq!(
            ResolvedLinter::from((&registry, "sh")).0.unwrap().command,
            "shellcheck"
        );
        assert!(ResolvedLinter::from((&registry, "rs")).0.is_none());
    }

    #[test]
    fn override_takes_precedence_over_builtin() {
        let registry = Registry::sample();
        let mut ov = std::collections::BTreeMap::new();
        ov.insert(
            "rs".to_string(),
            ServerSpec {
                extensions: vec!["rs".into()],
                command: "my-ra".into(),
                args: vec![],
                language_id: "rust".into(),
                root_markers: vec![".git".into()],
                package: None,
            },
        );
        assert_eq!(
            ResolvedServer::from((&registry, "rs", &ov))
                .0
                .unwrap()
                .command,
            "my-ra"
        );
        assert_eq!(
            ResolvedServer::from((&registry, "go", &ov))
                .0
                .unwrap()
                .command,
            "gopls"
        );
        assert!(ResolvedServer::from((&registry, "zzz", &ov)).0.is_none());
    }
}

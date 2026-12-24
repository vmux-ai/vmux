use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::{Added, Commands, Component, Entity, Query, With};
use serde::Deserialize;
use vmux_feature::manifest::{FeatureManifest, FeatureManifestOwner};
#[cfg(test)]
use vmux_feature::manifest::{FeatureManifestSource, FeaturePlugin};
#[cfg(test)]
use vmux_path::Executable;

pub(crate) struct RegistryPlugin;

impl Plugin for RegistryPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load);
    }
}

#[derive(Deserialize)]
struct EditorPolicies {
    lsp: LspRegistry,
}

#[derive(Component, Debug, Clone, Deserialize)]
pub(crate) struct LspRegistry {
    servers: Vec<ServerSpec>,
    linters: Vec<LinterSpec>,
}

fn load(
    manifests: Query<
        (Entity, &FeatureManifest),
        (
            Added<FeatureManifest>,
            With<FeatureManifestOwner<crate::Feature>>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, manifest) in &manifests {
        let policies = manifest
            .policies
            .parse::<EditorPolicies>()
            .expect("editor feature manifest contains valid policies");
        if let Some(policies) = policies {
            commands.entity(entity).insert(policies.lsp);
        }
    }
}

pub(crate) struct ResolvedServer(pub(crate) Option<ServerSpec>);

impl
    From<(
        &LspRegistry,
        &str,
        &std::collections::BTreeMap<String, ServerSpec>,
    )> for ResolvedServer
{
    fn from(
        (registry, extension, overrides): (
            &LspRegistry,
            &str,
            &std::collections::BTreeMap<String, ServerSpec>,
        ),
    ) -> Self {
        Self(overrides.get(extension).cloned().or_else(|| {
            registry
                .servers
                .iter()
                .find(|server| server.supports(extension))
                .cloned()
        }))
    }
}

pub(crate) struct ResolvedPackage<'a>(pub(crate) Option<&'a str>);

impl<'a> From<(&'a LspRegistry, &str)> for ResolvedPackage<'a> {
    fn from((registry, extension): (&'a LspRegistry, &str)) -> Self {
        Self(
            registry
                .servers
                .iter()
                .find(|server| server.supports(extension))
                .and_then(|server| server.package.as_deref()),
        )
    }
}

pub(crate) struct ResolvedLinter(pub(crate) Option<LinterSpec>);

impl From<(&LspRegistry, &str)> for ResolvedLinter {
    fn from((registry, extension): (&LspRegistry, &str)) -> Self {
        Self(
            registry
                .linters
                .iter()
                .find(|linter| linter.supports(extension))
                .cloned(),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ServerSpec {
    #[serde(default)]
    pub(crate) extensions: Vec<String>,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    pub language_id: String,
    #[serde(default)]
    pub root_markers: Vec<String>,
    #[serde(default)]
    pub(crate) package: Option<String>,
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

    fn supports(&self, extension: &str) -> bool {
        self.extensions
            .iter()
            .any(|candidate| candidate == extension)
    }

    pub(crate) fn workspace_root(&self, start: &Path) -> PathBuf {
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
pub(crate) enum LintFormat {
    Ruff,
    Eslint,
    Shellcheck,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct LinterSpec {
    extensions: Vec<String>,
    pub(crate) command: String,
    #[serde(default)]
    pub(crate) args: Vec<String>,
    pub(crate) format: LintFormat,
}

impl LinterSpec {
    fn supports(&self, extension: &str) -> bool {
        self.extensions
            .iter()
            .any(|candidate| candidate == extension)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct ForeignFeature;

    impl FeatureManifestSource for ForeignFeature {
        const SOURCE: &'static str = "(policies: Some((unrelated: true)))";

        fn cache() -> &'static std::sync::OnceLock<vmux_feature::manifest::FeatureManifest> {
            static CACHE: std::sync::OnceLock<vmux_feature::manifest::FeatureManifest> =
                std::sync::OnceLock::new();
            &CACHE
        }
    }

    impl LspRegistry {
        fn sample() -> Self {
            crate::Feature::manifest()
                .policies
                .parse::<EditorPolicies>()
                .unwrap()
                .unwrap()
                .lsp
        }
    }

    #[test]
    fn load_ignores_other_feature_policies() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            FeaturePlugin::<crate::Feature>::default(),
            FeaturePlugin::<ForeignFeature>::default(),
        ));
        app.add_plugins(RegistryPlugin);
        app.update();

        let registries = app
            .world_mut()
            .query::<&LspRegistry>()
            .iter(app.world())
            .count();
        assert_eq!(registries, 1);
    }

    #[test]
    fn known_extensions_map_to_servers() {
        let registry = LspRegistry::sample();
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
        assert_eq!(
            ResolvedServer::from((&registry, "cpp", &overrides))
                .0
                .unwrap()
                .language_id,
            "cpp"
        );
        assert!(
            ResolvedServer::from((&registry, "xyzzy", &overrides))
                .0
                .is_none()
        );
    }

    #[test]
    fn known_extensions_map_to_preferred_packages() {
        let registry = LspRegistry::sample();
        for (extension, package) in [
            ("rs", "rust-analyzer"),
            ("py", "pyright"),
            ("tsx", "typescript-language-server"),
            ("go", "gopls"),
            ("cpp", "clangd"),
            ("lua", "lua-language-server"),
            ("rb", "solargraph"),
            ("zig", "zls"),
            ("sh", "bash-language-server"),
            ("json", "json-lsp"),
            ("yaml", "yaml-language-server"),
            ("toml", "taplo"),
            ("md", "marksman"),
            ("java", "jdtls"),
        ] {
            assert_eq!(
                ResolvedPackage::from((&registry, extension)).0,
                Some(package)
            );
        }
        assert_eq!(ResolvedPackage::from((&registry, "xyzzy")).0, None);
    }

    #[test]
    fn executable_lookup_finds_a_real_binary() {
        assert!(Executable::find("cargo").is_some());
        assert!(Executable::find("definitely-not-a-real-binary-zzz").is_none());
    }

    #[test]
    fn workspace_root_finds_marker_ancestor() {
        let tmp = vmux_test::TestTempDir::new("vmux-ed-src-host-lsp-registry").unwrap();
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
        let tmp = vmux_test::TestTempDir::new("vmux-ed-src-host-lsp-registry").unwrap();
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
        let registry = LspRegistry::sample();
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
        let registry = LspRegistry::sample();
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

use std::any::TypeId;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::{Commands, Component};
use vmux_contract::event::FileDiagnostic;
use vmux_ecs::channel::{ChannelReceiver, ChannelSender};
use vmux_manifest::manifest::{FeatureId, ManifestPlugin};
use vmux_tool::ProviderBinding;
use vmux_tool::io::ObservationIoPlugin;
use vmux_tool::observation::{Handler, PackageProvider};

pub use vmux_lsp::{
    DiagnosticsInbox as LspDiagnosticsInbox, DiagnosticsSender as LspDiagnosticsSender,
    Document as OpenDoc, LspRuntimePlugin, ReceivedDiagnostics as PathDiagnostics, ServerKey,
    catalog, client, framing, install_runtime, lint, purl, reader, registry, server_request, store,
    target, uri, wire, workspace_edit,
};

pub mod manager;
pub mod manager_page;
pub mod semantic;

pub struct LspPlugin;

impl Plugin for LspPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ManifestPlugin::new(crate::Feature::MANIFEST),
            registry::RegistryPlugin::<crate::Feature>::default(),
            LspRuntimePlugin,
            manager::ManagerPlugin,
            manager_page::LspPagePlugin,
        ))
        .add_systems(Startup, spawn_tool_provider);
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<ObservationIoPlugin>(),
            "LspPlugin requires vmux_tool::io::ObservationIoPlugin"
        );
    }
}

fn spawn_tool_provider(mut commands: Commands) {
    let provider = commands
        .spawn(ProviderBinding {
            feature: FeatureId(TypeId::of::<crate::Feature>()),
            index: 0,
        })
        .id();
    commands.entity(provider).insert((Handler, PackageProvider));
}

#[derive(Component, Clone)]
pub struct LintDiagnosticsSender(pub(crate) ChannelSender<(PathBuf, Vec<FileDiagnostic>)>);

#[derive(Component)]
pub(crate) struct LintDiagnosticsInbox(pub(crate) ChannelReceiver<(PathBuf, Vec<FileDiagnostic>)>);

#[cfg(test)]
mod tests {
    use serde::Deserialize;
    use vmux_lsp::registry::{
        LintFormat, Registry, ResolvedLinter, ResolvedPackage, ResolvedServer,
    };
    use vmux_manifest::manifest::{FeatureManifest, ParsedManifestSection};

    #[derive(Deserialize)]
    struct EditorPolicies {
        lsp: Registry,
    }

    fn editor_registry() -> Registry {
        let manifest: &'static FeatureManifest = crate::Feature::MANIFEST.into();
        ParsedManifestSection::<EditorPolicies>::try_from(&manifest.policies)
            .unwrap()
            .0
            .unwrap()
            .lsp
    }

    #[test]
    fn editor_manifest_maps_known_languages_packages_and_linters() {
        let registry = editor_registry();
        let overrides = Default::default();
        assert_eq!(
            ResolvedServer::from((&registry, "rs", &overrides))
                .0
                .unwrap()
                .command,
            "rust-analyzer"
        );
        assert_eq!(
            ResolvedServer::from((&registry, "cpp", &overrides))
                .0
                .unwrap()
                .language_id,
            "cpp"
        );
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
    }
}

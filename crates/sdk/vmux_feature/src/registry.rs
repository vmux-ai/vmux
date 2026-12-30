use std::collections::HashMap;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ScheduleLabel;

use crate::cli::CliCommandManifest;
use crate::manifest::{FeatureId, FeatureManifest};

pub struct RegistryPlugin;

impl Plugin for RegistryPlugin {
    fn build(&self, app: &mut App) {
        app.init_schedule(Freeze).add_systems(Freeze, freeze);
    }

    fn finish(&self, app: &mut App) {
        if app
            .world_mut()
            .query_filtered::<Entity, With<Registry>>()
            .iter(app.world())
            .next()
            .is_some()
        {
            return;
        }
        app.world_mut().run_schedule(Freeze);
    }
}

#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
struct Freeze;

fn freeze(
    registries: Query<&Registry>,
    sources: Query<(&FeatureId, &Name, &FeatureManifest)>,
    page_bindings: Query<&crate::RegisteredPageBinding>,
    command_bindings: Query<&crate::RegisteredCommandBinding>,
    mut commands: Commands,
) {
    if !registries.is_empty() {
        return;
    }
    let mut entries = HashMap::new();
    for (id, name, manifest) in &sources {
        entries.insert(
            *id,
            Entry {
                owner: name.as_str().to_string(),
                manifest: manifest.clone(),
            },
        );
    }
    let mut ordered: Vec<(&str, &FeatureManifest)> = entries
        .values()
        .map(|entry| (entry.owner.as_str(), &entry.manifest))
        .collect();
    ordered.sort_by_key(|(owner, _)| *owner);
    Claims::try_from(ordered.as_slice())
        .unwrap_or_else(|error| panic!("invalid feature registry: {error}"));
    for (&owner, entry) in &entries {
        for binding in &page_bindings {
            if binding.owner != owner {
                continue;
            }
            assert!(
                entry.manifest.pages == binding.manifest.pages,
                "invalid feature registry: accepted page declarations differ from cached Rust bindings"
            );
            let page = match binding.selector {
                None => binding.manifest.pages.first().unwrap_or_else(|| {
                    panic!(
                        "invalid feature registry: feature {} has no pages",
                        binding.type_name
                    )
                }),
                Some(selector) => {
                    let mut selected = None;
                    for page in &binding.manifest.pages {
                        if page.name != selector {
                            continue;
                        }
                        assert!(
                            selected.is_none(),
                            "invalid feature registry: feature {} contains duplicate page {selector}",
                            binding.type_name
                        );
                        selected = Some(page);
                    }
                    selected.unwrap_or_else(|| {
                        panic!(
                            "invalid feature registry: feature {} has no page named {selector}",
                            binding.type_name
                        )
                    })
                }
            };
            for state in binding.states {
                assert!(
                    page.permissions
                        .iter()
                        .any(|permission| permission == state),
                    "invalid feature registry: page {} does not permit subscribed UI state {state}",
                    page.url
                );
            }
        }
        for binding in &command_bindings {
            if binding.owner != owner {
                continue;
            }
            assert!(
                entry.manifest.commands == binding.manifest.commands,
                "invalid feature registry: accepted command declarations differ from cached Rust bindings"
            );
            if let Some(selector) = binding.selector {
                let matches = binding
                    .manifest
                    .commands
                    .iter()
                    .filter(|command| command.id == selector)
                    .count();
                assert!(
                    matches == 1,
                    "invalid feature registry: feature must declare command {selector} exactly once"
                );
            }
        }
    }
    commands.spawn((Name::new("Feature registry"), Registry(entries)));
}

#[derive(serde::Deserialize)]
pub(crate) struct Entry {
    owner: String,
    pub(crate) manifest: FeatureManifest,
}

#[derive(Component)]
pub struct Registry(pub(crate) HashMap<FeatureId, Entry>);

struct Claims;

impl TryFrom<&[(&str, &FeatureManifest)]> for Claims {
    type Error = String;

    fn try_from(entries: &[(&str, &FeatureManifest)]) -> Result<Self, Self::Error> {
        let mut claimed: HashMap<(&'static str, String), String> = HashMap::new();
        let mut claim = |kind: &'static str, key: &str, owner: &str| -> Result<(), String> {
            if key.trim().is_empty() {
                return Err(format!("{kind} owned by `{owner}` requires an identifier"));
            }
            if let Some(first) = claimed.insert((kind, key.to_owned()), owner.to_owned()) {
                return Err(format!(
                    "duplicate {kind} `{key}` owned by `{first}` and `{owner}`"
                ));
            }
            Ok(())
        };
        for &(owner, manifest) in entries {
            for flag in &manifest.flags {
                claim("flag", &flag.key, owner)?;
            }
            for provider in &manifest.auth_providers {
                claim("auth provider", &provider.id, owner)?;
            }
            for page in &manifest.pages {
                claim("page", &page.url, owner)?;
            }
            for command in &manifest.commands {
                claim("command", &command.id, owner)?;
                for alias in &command.aliases {
                    claim("command", alias, owner)?;
                }
            }
            for command in &manifest.command_bar {
                claim("command bar entry", &command.id, owner)?;
            }
            for engine in &manifest.search_engines {
                claim("search engine", &engine.id, owner)?;
            }
            for provider in &manifest.tool_providers {
                claim("tool provider", &provider.id, owner)?;
            }
            for tool in &manifest.tools {
                claim("tool", &tool.name, owner)?;
                for alias in &tool.aliases {
                    claim("tool", alias, owner)?;
                }
            }
            for workflow in &manifest.workflows {
                claim("workflow", &workflow.id, owner)?;
                claim("workflow slash", &workflow.slash, owner)?;
            }
            for server in &manifest.mcp_servers {
                claim("MCP server", &server.id, owner)?;
            }
            if let Some(cli) = &manifest.cli {
                let mut stack: Vec<&CliCommandManifest> = cli.commands.iter().collect();
                while let Some(command) = stack.pop() {
                    claim("CLI command", &command.id, owner)?;
                    stack.extend(command.commands.iter());
                }
            }
        }
        Ok(Self)
    }
}

#[cfg(test)]
mod tests {
    use std::any::type_name;
    use std::fs;
    use std::panic::{self, AssertUnwindSafe};
    use std::path::Path;
    use std::sync::OnceLock;

    use super::*;
    use crate::FeatureBindingPlugin;
    use crate::manifest::{FeatureDeclaration, FeatureManifestOwner, FeaturePlugin};

    struct Feature;
    struct Conflict;
    struct MissingBinding;
    struct UnpermittedPage;

    impl Feature {
        const MANIFEST: FeatureDeclaration<Self> = FeatureDeclaration::new(
            r#"(
                commands: [(id: "example.open", aliases: ["open"], label: "Open", group: "File")],
            )"#,
            || {
                static CACHE: OnceLock<FeatureManifest> = OnceLock::new();
                &CACHE
            },
        );
    }

    impl Conflict {
        const MANIFEST: FeatureDeclaration<Self> = FeatureDeclaration::new(
            r#"(
                commands: [(id: "open", label: "Open", group: "File")],
            )"#,
            || {
                static CACHE: OnceLock<FeatureManifest> = OnceLock::new();
                &CACHE
            },
        );
    }

    impl MissingBinding {
        const MANIFEST: FeatureDeclaration<Self> = FeatureDeclaration::new(
            r#"(commands: [(id: "present", label: "Present", group: "File")])"#,
            || {
                static CACHE: OnceLock<FeatureManifest> = OnceLock::new();
                &CACHE
            },
        );
    }

    impl UnpermittedPage {
        const MANIFEST: FeatureDeclaration<Self> = FeatureDeclaration::new(
            r#"(pages: [(
                url: "vmux://restricted/", title: "Restricted", permissions: ["Allowed"],
            )])"#,
            || {
                static CACHE: OnceLock<FeatureManifest> = OnceLock::new();
                &CACHE
            },
        );
    }

    const OPEN_COMMAND_BINDING: crate::CommandBindingRegistration =
        crate::CommandBindingRegistration {
            owner: FeatureId::of::<Feature>,
            source: Feature::MANIFEST.source,
            cache: Feature::MANIFEST.cache,
            selector: Some("example.open"),
        };

    #[test]
    #[should_panic(expected = "does not permit subscribed UI state Denied")]
    fn registry_finish_refuses_page_subscriptions_before_the_host_runs() {
        let mut app = App::new();
        app.add_plugins((
            RegistryPlugin,
            FeaturePlugin::new(UnpermittedPage::MANIFEST),
            FeatureBindingPlugin::page(crate::PageBindingRegistration {
                owner: FeatureId::of::<UnpermittedPage>,
                source: UnpermittedPage::MANIFEST.source,
                cache: UnpermittedPage::MANIFEST.cache,
                type_name: type_name::<UnpermittedPage>,
                selector: None,
                states: &["Denied"],
            }),
        ));
        app.finish();
    }

    #[test]
    #[should_panic(expected = "feature must declare command absent exactly once")]
    fn registry_finish_refuses_an_owned_command_selector_missing_from_its_declaration() {
        let mut app = App::new();
        app.add_plugins((
            RegistryPlugin,
            FeaturePlugin::new(MissingBinding::MANIFEST),
            FeatureBindingPlugin::command(crate::CommandBindingRegistration {
                owner: FeatureId::of::<MissingBinding>,
                source: MissingBinding::MANIFEST.source,
                cache: MissingBinding::MANIFEST.cache,
                selector: Some("absent"),
            }),
        ));
        app.finish();
    }

    #[test]
    fn bindings_are_app_scoped_and_deduplicated() {
        let mut isolated = App::new();
        isolated.add_plugins((
            RegistryPlugin,
            FeaturePlugin::new(UnpermittedPage::MANIFEST),
        ));
        isolated.finish();
        assert!(
            UnpermittedPage::MANIFEST
                .registered(
                    isolated
                        .world_mut()
                        .query::<&Registry>()
                        .single(isolated.world())
                        .unwrap()
                )
                .is_some()
        );

        let mut app = App::new();
        let page = crate::PageBindingRegistration {
            owner: FeatureId::of::<UnpermittedPage>,
            source: UnpermittedPage::MANIFEST.source,
            cache: UnpermittedPage::MANIFEST.cache,
            type_name: type_name::<UnpermittedPage>,
            selector: None,
            states: &["Allowed"],
        };
        app.add_plugins((
            RegistryPlugin,
            FeaturePlugin::new(Feature::MANIFEST),
            FeaturePlugin::new(UnpermittedPage::MANIFEST),
            FeatureBindingPlugin::pages(&[page, page]),
            FeatureBindingPlugin::command(OPEN_COMMAND_BINDING),
            FeatureBindingPlugin::command(OPEN_COMMAND_BINDING),
        ));
        app.finish();
        assert_eq!(
            app.world_mut()
                .query::<&crate::RegisteredPageBinding>()
                .iter(app.world())
                .count(),
            1
        );
        assert_eq!(
            app.world_mut()
                .query::<&crate::RegisteredCommandBinding>()
                .iter(app.world())
                .count(),
            1
        );
    }

    #[test]
    fn repeated_registration_freezes_one_manifest_and_projection() {
        let mut app = App::new();
        app.add_plugins((
            RegistryPlugin,
            FeaturePlugin::new(Feature::MANIFEST),
            FeaturePlugin::new(Feature::MANIFEST),
            FeatureBindingPlugin::command(OPEN_COMMAND_BINDING),
        ));
        app.finish();
        app.finish();
        assert!(
            Feature::MANIFEST
                .registered(
                    app.world_mut()
                        .query::<&Registry>()
                        .single(app.world())
                        .unwrap()
                )
                .is_some()
        );
        assert_eq!(
            app.world_mut()
                .query_filtered::<Entity, With<FeatureManifestOwner<Feature>>>()
                .iter(app.world())
                .count(),
            1
        );
    }

    #[test]
    #[should_panic(expected = "duplicate command `open`")]
    fn aliases_cannot_claim_another_feature_command() {
        let mut app = App::new();
        app.add_plugins((
            RegistryPlugin,
            FeaturePlugin::new(Feature::MANIFEST),
            FeaturePlugin::new(Conflict::MANIFEST),
        ));
        app.finish();
    }

    #[test]
    fn bundled_manifests_have_unique_ownership() {
        let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap();
        let mut manifests = Vec::new();
        for group in ["product/feature", "product", "sdk", "product/app"] {
            for entry in fs::read_dir(crates.join(group)).unwrap() {
                let crate_dir = entry.unwrap().path();
                let Some(path) = crate::manifest::ManifestLocation::try_from(crate_dir.as_path())
                    .unwrap()
                    .0
                else {
                    continue;
                };
                let owner = path.display().to_string();
                let manifest = FeatureManifest::parse(&fs::read_to_string(&path).unwrap());
                manifests.push((owner, manifest));
            }
        }
        let entries: Vec<(&str, &FeatureManifest)> = manifests
            .iter()
            .map(|(owner, manifest)| (owner.as_str(), manifest))
            .collect();
        Claims::try_from(entries.as_slice()).unwrap();
        assert!(manifests.len() >= 20);
    }

    struct ExternalBindings;

    impl ExternalBindings {
        const SOURCE: &'static str = r#"(
            pages: [(url: "vmux://bound/", title: "Bound", permissions: ["Allowed"])],
            commands: [(id: "bound.open", label: "Open", group: "File")],
        )"#;

        const MANIFEST: FeatureDeclaration<Self> = FeatureDeclaration::new(Self::SOURCE, || {
            static CACHE: OnceLock<FeatureManifest> = OnceLock::new();
            &CACHE
        });
    }

    #[test]
    fn external_registration_preserves_cached_bindings_and_refuses_changed_permissions_or_routes() {
        let page_binding = crate::PageBindingRegistration {
            owner: FeatureId::of::<ExternalBindings>,
            source: ExternalBindings::MANIFEST.source,
            cache: ExternalBindings::MANIFEST.cache,
            type_name: type_name::<ExternalBindings>,
            selector: None,
            states: &["Allowed"],
        };
        let command_binding = crate::CommandBindingRegistration {
            owner: FeatureId::of::<ExternalBindings>,
            source: ExternalBindings::MANIFEST.source,
            cache: ExternalBindings::MANIFEST.cache,
            selector: Some("bound.open"),
        };
        for source in [
            ExternalBindings::SOURCE.replace("Allowed", "Denied"),
            ExternalBindings::SOURCE.replace("vmux://bound/", "vmux://other/"),
            ExternalBindings::SOURCE.replace("bound.open", "bound.other"),
        ] {
            let mut app = App::new();
            app.add_plugins((
                RegistryPlugin,
                FeaturePlugin::<ExternalBindings>::from_manifest(
                    FeatureManifest::try_parse(&source).unwrap(),
                ),
                FeatureBindingPlugin::page(page_binding),
                FeatureBindingPlugin::command(command_binding),
            ));
            assert!(panic::catch_unwind(AssertUnwindSafe(|| app.finish())).is_err());
        }
        let source = ExternalBindings::SOURCE.replacen(
            '(',
            "(metadata: Some((id: \"bound\", version: \"1.0.0\")),",
            1,
        );
        let mut app = App::new();
        app.add_plugins((
            RegistryPlugin,
            crate::manifest::CompositionPlugin::default(),
            FeaturePlugin::<ExternalBindings>::from_manifest(
                FeatureManifest::try_parse(&source).unwrap(),
            ),
            FeatureBindingPlugin::page(page_binding),
            FeatureBindingPlugin::command(command_binding),
        ));
        app.finish();
        app.cleanup();
        assert!(
            ExternalBindings::MANIFEST
                .registered(
                    app.world_mut()
                        .query::<&Registry>()
                        .single(app.world())
                        .unwrap()
                )
                .is_some()
        );
    }
}

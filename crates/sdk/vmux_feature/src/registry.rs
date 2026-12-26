use std::collections::HashMap;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ScheduleLabel;
use bevy_ecs::system::SystemParam;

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

#[derive(SystemParam)]
struct RegisteredBindings<'w, 's> {
    pages: Query<'w, 's, &'static crate::RegisteredPageBinding>,
    commands: Query<'w, 's, &'static crate::RegisteredCommandBinding>,
}

impl RegisteredBindings<'_, '_> {
    fn validate_owner(&self, owner: FeatureId, manifest: &FeatureManifest) -> Result<(), String> {
        for binding in &self.pages {
            if binding.owner != owner {
                continue;
            }
            if manifest.pages != binding.manifest.pages {
                return Err("accepted page declarations differ from cached Rust bindings".into());
            }
            let page = match binding.selector {
                None => binding
                    .manifest
                    .pages
                    .first()
                    .ok_or_else(|| format!("feature {} has no pages", binding.type_name))?,
                Some(selector) => {
                    let mut selected = None;
                    for page in &binding.manifest.pages {
                        if page.name != selector {
                            continue;
                        }
                        if selected.is_some() {
                            return Err(format!(
                                "feature {} contains duplicate page {selector}",
                                binding.type_name
                            ));
                        }
                        selected = Some(page);
                    }
                    selected.ok_or_else(|| {
                        format!("feature {} has no page named {selector}", binding.type_name)
                    })?
                }
            };
            for state in binding.states {
                if !page
                    .permissions
                    .iter()
                    .any(|permission| permission == state)
                {
                    return Err(format!(
                        "page {} does not permit subscribed UI state {state}",
                        page.url
                    ));
                }
            }
        }
        for binding in &self.commands {
            if binding.owner != owner {
                continue;
            }
            if manifest.commands != binding.manifest.commands {
                return Err(
                    "accepted command declarations differ from cached Rust bindings".into(),
                );
            }
            if let Some(selector) = binding.selector {
                let matches = binding
                    .manifest
                    .commands
                    .iter()
                    .filter(|command| command.id == selector)
                    .count();
                if matches != 1 {
                    return Err(format!(
                        "feature must declare command {selector} exactly once"
                    ));
                }
            }
        }
        Ok(())
    }
}

fn freeze(
    registries: Query<&Registry>,
    sources: Query<(&FeatureId, &Name, &FeatureManifest)>,
    bindings: RegisteredBindings,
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
    let mut claim_entries = HashMap::new();
    let mut claims = Claims(&mut claim_entries);
    let mut ordered = entries.values().collect::<Vec<_>>();
    ordered.sort_by(|first, second| first.owner.cmp(&second.owner));
    for entry in ordered {
        claims
            .include(&entry.owner, &entry.manifest)
            .unwrap_or_else(|error| panic!("invalid feature registry: {error}"));
    }
    for (owner, entry) in &entries {
        bindings
            .validate_owner(*owner, &entry.manifest)
            .unwrap_or_else(|error| panic!("invalid feature registry: {error}"));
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

struct Claims<'a>(&'a mut HashMap<(&'static str, String), String>);

impl Claims<'_> {
    fn include(&mut self, owner: &str, manifest: &FeatureManifest) -> Result<(), String> {
        for flag in &manifest.flags {
            self.claim("flag", &flag.key, owner)?;
        }
        for provider in &manifest.auth_providers {
            self.claim("auth provider", &provider.id, owner)?;
        }
        for page in &manifest.pages {
            self.claim("page", &page.url, owner)?;
        }
        for command in &manifest.commands {
            self.claim("command", &command.id, owner)?;
            for alias in &command.aliases {
                self.claim("command", alias, owner)?;
            }
        }
        for command in &manifest.command_bar {
            self.claim("command bar entry", &command.id, owner)?;
        }
        for engine in &manifest.search_engines {
            self.claim("search engine", &engine.id, owner)?;
        }
        for provider in &manifest.tool_providers {
            self.claim("tool provider", &provider.id, owner)?;
        }
        for tool in &manifest.tools {
            self.claim("tool", &tool.name, owner)?;
            for alias in &tool.aliases {
                self.claim("tool", alias, owner)?;
            }
        }
        for workflow in &manifest.workflows {
            self.claim("workflow", &workflow.id, owner)?;
            self.claim("workflow slash", &workflow.slash, owner)?;
        }
        for server in &manifest.mcp_servers {
            self.claim("MCP server", &server.id, owner)?;
        }
        if let Some(cli) = &manifest.cli {
            self.cli(owner, &cli.commands)?;
        }
        Ok(())
    }

    fn cli(&mut self, owner: &str, commands: &[CliCommandManifest]) -> Result<(), String> {
        for command in commands {
            self.claim("CLI command", &command.id, owner)?;
            self.cli(owner, &command.commands)?;
        }
        Ok(())
    }

    fn claim(&mut self, kind: &'static str, key: &str, owner: &str) -> Result<(), String> {
        if key.trim().is_empty() {
            return Err(format!("{kind} owned by `{owner}` requires an identifier"));
        }
        if let Some(first) = self.0.insert((kind, key.to_owned()), owner.to_owned()) {
            return Err(format!(
                "duplicate {kind} `{key}` owned by `{first}` and `{owner}`"
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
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
                static CACHE: std::sync::OnceLock<FeatureManifest> = std::sync::OnceLock::new();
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
                static CACHE: std::sync::OnceLock<FeatureManifest> = std::sync::OnceLock::new();
                &CACHE
            },
        );
    }

    impl MissingBinding {
        const MANIFEST: FeatureDeclaration<Self> = FeatureDeclaration::new(
            r#"(commands: [(id: "present", label: "Present", group: "File")])"#,
            || {
                static CACHE: std::sync::OnceLock<FeatureManifest> = std::sync::OnceLock::new();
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
                static CACHE: std::sync::OnceLock<FeatureManifest> = std::sync::OnceLock::new();
                &CACHE
            },
        );
    }

    const OPEN_COMMAND_BINDING: crate::CommandBindingRegistration =
        crate::CommandBindingRegistration::of(Feature::MANIFEST, Some("example.open"));

    #[test]
    #[should_panic(expected = "does not permit subscribed UI state Denied")]
    fn registry_finish_refuses_page_subscriptions_before_the_host_runs() {
        let mut app = App::new();
        app.add_plugins((
            RegistryPlugin,
            FeaturePlugin::new(UnpermittedPage::MANIFEST),
            FeatureBindingPlugin::page(crate::PageBindingRegistration::of(
                UnpermittedPage::MANIFEST,
                None,
                &["Denied"],
            )),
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
            FeatureBindingPlugin::command(crate::CommandBindingRegistration::of(
                MissingBinding::MANIFEST,
                Some("absent"),
            )),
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
        let page =
            crate::PageBindingRegistration::of(UnpermittedPage::MANIFEST, None, &["Allowed"]);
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
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap();
        let mut claim_entries = HashMap::new();
        let mut claims = Claims(&mut claim_entries);
        let mut count = 0;
        for group in ["product/feature", "product", "sdk", "product/app"] {
            for entry in std::fs::read_dir(crates.join(group)).unwrap() {
                let crate_dir = entry.unwrap().path();
                let Some(path) = crate::manifest::ManifestLocation::try_from(crate_dir.as_path())
                    .unwrap()
                    .0
                else {
                    continue;
                };
                let owner = Box::leak(path.display().to_string().into_boxed_str());
                let manifest = FeatureManifest::parse(&std::fs::read_to_string(&path).unwrap());
                claims.include(owner, &manifest).unwrap();
                count += 1;
            }
        }
        assert!(count >= 20);
    }

    struct ExternalBindings;

    impl ExternalBindings {
        const SOURCE: &'static str = r#"(
            pages: [(url: "vmux://bound/", title: "Bound", permissions: ["Allowed"])],
            commands: [(id: "bound.open", label: "Open", group: "File")],
        )"#;

        const MANIFEST: FeatureDeclaration<Self> = FeatureDeclaration::new(Self::SOURCE, || {
            static CACHE: std::sync::OnceLock<FeatureManifest> = std::sync::OnceLock::new();
            &CACHE
        });
    }

    #[test]
    fn external_registration_preserves_cached_bindings_and_refuses_changed_permissions_or_routes() {
        let page_binding =
            crate::PageBindingRegistration::of(ExternalBindings::MANIFEST, None, &["Allowed"]);
        let command_binding =
            crate::CommandBindingRegistration::of(ExternalBindings::MANIFEST, Some("bound.open"));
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
            assert!(
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| app.finish())).is_err()
            );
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

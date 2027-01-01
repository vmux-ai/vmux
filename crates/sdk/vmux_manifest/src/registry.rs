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
mod tests;

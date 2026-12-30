use std::collections::BTreeMap;

use bevy_app::{App, Last, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_api::inspect::{
    AdapterRole, CompositionProfileView, PluginDescriptorRow, PluginGraphSnapshot, RuntimeTargetRow,
};
use vmux_manifest::manifest::{FeatureManifest, Profile};

use crate::{
    DeclaredPlugin, InspectProbeSet, InspectProbeUpdateSet, PluginGraphCatalog, Projection,
    RuntimeIdentity, Subscription, Watchers,
};

pub(crate) struct GraphProbePlugin;

impl Plugin for GraphProbePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<RuntimesRequest>()
            .add_message::<RuntimesResponse>()
            .add_message::<GraphRequest>()
            .add_message::<GraphResponse>()
            .add_systems(Update, collect_requests.in_set(InspectProbeUpdateSet))
            .add_systems(Last, collect.in_set(InspectProbeSet::Collect));
    }
}

#[derive(Message, Clone)]
pub struct RuntimesRequest {
    pub correlation_id: u64,
}

#[derive(Message, Clone)]
pub struct RuntimesResponse {
    pub correlation_id: u64,
    pub runtimes: Vec<RuntimeTargetRow>,
}

#[derive(Message, Clone)]
pub struct GraphRequest {
    pub correlation_id: u64,
}

#[derive(Message, Clone)]
pub struct GraphResponse {
    pub correlation_id: u64,
    pub graph: PluginGraphSnapshot,
}

#[derive(Clone, Copy)]
pub struct SourcePath<'a>(pub &'a str);

impl From<SourcePath<'_>> for String {
    fn from(path: SourcePath<'_>) -> Self {
        let trimmed = path.0.trim().trim_start_matches("crate::");
        trimmed
            .split("::")
            .next()
            .unwrap_or(trimmed)
            .split('<')
            .next()
            .unwrap_or(trimmed)
            .to_string()
    }
}

impl From<SourcePath<'_>> for Option<String> {
    fn from(path: SourcePath<'_>) -> Self {
        let crate_name = String::from(path);
        if !crate_name.starts_with("vmux_") {
            return None;
        }
        let bucket = match crate_name.as_str() {
            "vmux_cli" | "vmux_desktop" | "vmux_mobile" | "vmux_tui" => "crates/product/app",
            "vmux_app" | "vmux_browser" | "vmux_vm" => "crates/product",
            "vmux_api" | "vmux_capture" | "vmux_ecs" | "vmux_manifest" | "vmux_flex"
            | "vmux_git" | "vmux_http" | "vmux_inspect" | "vmux_job" | "vmux_lsp"
            | "vmux_macro" | "vmux_markdown" | "vmux_mcp" | "vmux_os" | "vmux_page"
            | "vmux_path" | "vmux_process" | "vmux_profile" | "vmux_project" | "vmux_sdk"
            | "vmux_store" | "vmux_test" | "vmux_time" | "vmux_transport" | "vmux_ui"
            | "vmux_window" => "crates/sdk",
            _ => "crates/product",
        };
        Some(format!("{bucket}/{crate_name}/src/lib.rs"))
    }
}

fn collect_requests(world: &mut World) {
    GraphProbe(false).apply(world);
}

fn collect(world: &mut World) {
    GraphProbe(true).apply(world);
}

struct GraphProbe(bool);

impl Command for GraphProbe {
    type Out = ();

    fn apply(self, world: &mut World) {
        let runtime_reqs: Vec<RuntimesRequest> = world
            .resource_mut::<bevy_ecs::message::Messages<RuntimesRequest>>()
            .drain()
            .collect();
        let graph_reqs: Vec<GraphRequest> = world
            .resource_mut::<bevy_ecs::message::Messages<GraphRequest>>()
            .drain()
            .collect();
        let active_watchers = self.0
            && world
                .query::<&Watchers>()
                .iter(world)
                .next()
                .is_some_and(|watchers| watchers.count > 0);
        let dirty_subs: Vec<Entity> = if active_watchers {
            let mut query = world.query::<(Entity, &Subscription)>();
            query
                .iter(world)
                .filter(|(_, sub)| sub.dirty)
                .map(|(entity, _)| entity)
                .collect()
        } else {
            Vec::new()
        };

        if runtime_reqs.is_empty() && graph_reqs.is_empty() && dirty_subs.is_empty() {
            return;
        }

        let Ok(runtimes) = ReadRuntimes.apply(world);
        for req in runtime_reqs {
            world.write_message(RuntimesResponse {
                correlation_id: req.correlation_id,
                runtimes: runtimes.clone(),
            });
        }

        if !graph_reqs.is_empty() || !dirty_subs.is_empty() {
            let Ok(graph) = ReadGraph {
                runtimes: runtimes.clone(),
            }
            .apply(world);
            for req in graph_reqs {
                world.write_message(GraphResponse {
                    correlation_id: req.correlation_id,
                    graph: graph.clone(),
                });
            }
            for entity in dirty_subs {
                if let Some(mut proj) = world.get_mut::<Projection>(entity) {
                    proj.runtimes = runtimes.clone();
                    proj.graph = graph.clone();
                }
            }
        }
    }
}

struct ReadRuntimes;

impl Command for ReadRuntimes {
    type Out = Result<Vec<RuntimeTargetRow>, std::convert::Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let mut query = world.query::<&RuntimeIdentity>();
        Ok(query.iter(world).map(RuntimeTargetRow::from).collect())
    }
}

struct ReadGraph {
    runtimes: Vec<RuntimeTargetRow>,
}

impl Command for ReadGraph {
    type Out = Result<PluginGraphSnapshot, std::convert::Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let runtime_id = self
            .runtimes
            .first()
            .map(|row| row.id.clone())
            .unwrap_or_else(|| format!("desktop-{}", std::process::id()));
        let Ok(profile) = FindProfile.apply(world);
        let Ok(manifests) = CollectManifests.apply(world);
        let catalog = world
            .query::<&PluginGraphCatalog>()
            .iter(world)
            .next()
            .map(|catalog| catalog.entries.clone())
            .unwrap_or_default();

        let mut rows: BTreeMap<String, PluginDescriptorRow> = BTreeMap::new();
        for entry in &catalog {
            let row = DeclaredDescriptorRow::from((entry, manifests.as_slice())).0;
            rows.insert(row.id.clone(), row);
        }
        for (owner, manifest) in &manifests {
            let id = manifest
                .metadata
                .as_ref()
                .map(|meta| meta.id.clone())
                .unwrap_or_else(|| String::from(SourcePath(owner)));
            if rows
                .values()
                .any(|row| row.crate_name == id || row.id == id)
            {
                continue;
            }
            let row = ManifestDescriptorRow::from((owner.as_str(), manifest, id)).0;
            rows.insert(row.id.clone(), row);
        }

        let plugins: Vec<PluginDescriptorRow> = rows.into_values().collect();
        let installed_count = plugins.iter().filter(|plugin| plugin.enabled).count() as u32;
        let declared_count = plugins.len() as u32;

        Ok(PluginGraphSnapshot {
            runtime_id,
            profile,
            plugins,
            installed_count,
            declared_count,
        })
    }
}

struct FindProfile;

impl Command for FindProfile {
    type Out = Result<CompositionProfileView, std::convert::Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let allow_mutate = crate::MUTATION_BUILD_ENABLED
            && world
                .query::<&crate::MutationPolicy>()
                .iter(world)
                .next()
                .is_none_or(|policy| policy.build_enabled);
        for archetype in world.archetypes().iter() {
            for entry in archetype.entities() {
                if let Some(profile) = world.get::<Profile>(entry.id()) {
                    let mut capabilities = profile.capabilities.clone();
                    let mut permissions = profile.permissions.clone();
                    if !allow_mutate {
                        capabilities.retain(|cap| cap != crate::INSPECT_MUTATE_PERMISSION);
                        permissions.retain(|perm| perm != crate::INSPECT_MUTATE_PERMISSION);
                    }
                    return Ok(CompositionProfileView {
                        target: profile.target.clone(),
                        capabilities,
                        permissions,
                    });
                }
            }
        }
        Ok(CompositionProfileView {
            target: "desktop".to_string(),
            capabilities: Vec::new(),
            permissions: Vec::new(),
        })
    }
}

struct CollectManifests;

impl Command for CollectManifests {
    type Out = Result<Vec<(String, FeatureManifest)>, std::convert::Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let mut manifests = Vec::new();
        for archetype in world.archetypes().iter() {
            for entry in archetype.entities() {
                let entity = entry.id();
                if let Some(manifest) = world.get::<FeatureManifest>(entity) {
                    let owner = world
                        .get::<Name>(entity)
                        .map(|name| name.as_str().to_string())
                        .unwrap_or_else(|| format!("Entity({})", entity.index()));
                    manifests.push((owner, manifest.clone()));
                }
            }
        }
        Ok(manifests)
    }
}

struct DeclaredDescriptorRow(PluginDescriptorRow);

impl From<(&DeclaredPlugin, &[(String, FeatureManifest)])> for DeclaredDescriptorRow {
    fn from((entry, manifests): (&DeclaredPlugin, &[(String, FeatureManifest)])) -> Self {
        let primary_plugin = entry.plugins.first().copied().unwrap_or(entry.option);
        let cleaned = primary_plugin.replace(' ', "");
        let crate_name = String::from(SourcePath(&cleaned));
        let matched = manifests.iter().find(|(owner, _)| {
            String::from(SourcePath(owner)) == crate_name
                || owner.contains(&format!("vmux_{}", entry.option))
        });

        let mut provides = Vec::new();
        let mut capabilities = Vec::new();
        let mut permissions = Vec::new();
        let mut pages = Vec::new();
        let mut commands = Vec::new();
        let mut tools = Vec::new();
        let mut targets: Vec<String> = entry
            .presets
            .iter()
            .map(|preset| (*preset).to_string())
            .collect();

        if let Some((_, manifest)) = matched {
            if let Some(meta) = &manifest.metadata {
                provides = meta.provides.clone();
                capabilities = meta.capabilities.clone();
                permissions = meta.permissions.clone();
                if !meta.targets.is_empty() {
                    targets = meta.targets.clone();
                }
            }
            pages = manifest.pages.iter().map(|page| page.url.clone()).collect();
            commands = manifest
                .commands
                .iter()
                .map(|command| command.id.clone())
                .collect();
            tools = manifest
                .tools
                .iter()
                .map(|tool| tool.name.clone())
                .collect();
        }

        let source_file = Option::<String>::from(SourcePath(&crate_name))
            .unwrap_or_else(|| entry.source_file.to_string());
        let source_line = if source_file == entry.source_file {
            entry.source_line
        } else {
            1
        };

        Self(PluginDescriptorRow {
            id: entry.option.to_string(),
            name: PluginDisplayName::from(entry.option).0,
            type_name: cleaned,
            adapter_role: PluginRole::from((
                crate_name.as_str(),
                entry.option,
                provides.as_slice(),
            ))
            .0,
            crate_name,
            feature_flag: entry.feature.to_string(),
            enabled: entry.enabled,
            dependencies: entry
                .requires
                .iter()
                .map(|dep| (*dep).to_string())
                .collect(),
            provides,
            capabilities,
            permissions,
            targets,
            pages,
            commands,
            tools,
            source_file,
            source_line,
        })
    }
}

struct ManifestDescriptorRow(PluginDescriptorRow);

impl From<(&str, &FeatureManifest, String)> for ManifestDescriptorRow {
    fn from((owner, manifest, id): (&str, &FeatureManifest, String)) -> Self {
        let crate_name = String::from(SourcePath(owner));
        let (dependencies, provides, capabilities, permissions, targets) =
            if let Some(meta) = &manifest.metadata {
                (
                    meta.dependencies.iter().map(|dep| dep.id.clone()).collect(),
                    meta.provides.clone(),
                    meta.capabilities.clone(),
                    meta.permissions.clone(),
                    meta.targets.clone(),
                )
            } else {
                (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new())
            };
        let source_file = Option::<String>::from(SourcePath(&crate_name)).unwrap_or_default();
        Self(PluginDescriptorRow {
            name: PluginDisplayName::from(id.as_str()).0,
            adapter_role: PluginRole::from((crate_name.as_str(), id.as_str(), provides.as_slice()))
                .0,
            id,
            type_name: owner.to_string(),
            crate_name,
            feature_flag: String::new(),
            enabled: true,
            dependencies,
            provides,
            capabilities,
            permissions,
            targets,
            pages: manifest.pages.iter().map(|page| page.url.clone()).collect(),
            commands: manifest
                .commands
                .iter()
                .map(|command| command.id.clone())
                .collect(),
            tools: manifest
                .tools
                .iter()
                .map(|tool| tool.name.clone())
                .collect(),
            source_file,
            source_line: 1,
        })
    }
}

struct PluginRole(AdapterRole);

impl From<(&str, &str, &[String])> for PluginRole {
    fn from((crate_name, option, provides): (&str, &str, &[String])) -> Self {
        if matches!(
            crate_name,
            "vmux_ecs" | "vmux_job" | "vmux_flex" | "vmux_inspect" | "vmux_app"
        ) || matches!(option, "ecs" | "jobs" | "flex" | "inspect")
        {
            return Self(AdapterRole::Core);
        }
        if matches!(crate_name, "vmux_window" | "vmux_desktop" | "vmux_mobile")
            || option.contains("native")
            || option.contains("mobile")
        {
            return Self(AdapterRole::Platform);
        }
        if !provides.is_empty()
            || option.contains("runtime")
            || option.contains("service")
            || option.contains("daemon")
            || option.contains("remote")
        {
            return Self(AdapterRole::Adapter);
        }
        Self(AdapterRole::Feature)
    }
}

struct PluginDisplayName(String);

impl From<&str> for PluginDisplayName {
    fn from(option: &str) -> Self {
        let mut out = String::new();
        for (idx, part) in option.split(['_', '-', '.']).enumerate() {
            if part.is_empty() {
                continue;
            }
            if idx > 0 {
                out.push(' ');
            }
            let mut chars = part.chars();
            if let Some(first) = chars.next() {
                out.extend(first.to_uppercase());
                out.push_str(chars.as_str());
            }
        }
        if out.is_empty() {
            Self(option.to_string())
        } else {
            Self(out)
        }
    }
}

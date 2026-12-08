use std::collections::BTreeMap;

use bevy_app::{App, Last, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_api::inspect::{
    AdapterRole, CompositionProfileView, PluginDescriptorRow, PluginGraphSnapshot, RuntimeTargetRow,
};
use vmux_feature::manifest::{FeatureManifest, Profile};

use crate::{
    DeclaredPlugin, InspectProbeSet, InspectProbeUpdateSet, InspectProjection, InspectSubscription,
    InspectWatchers, PluginGraphCatalog, RuntimeIdentity,
};

pub(crate) struct GraphProbePlugin;

impl Plugin for GraphProbePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<InspectRuntimesRequest>()
            .add_message::<InspectRuntimesResponse>()
            .add_message::<InspectGraphRequest>()
            .add_message::<InspectGraphResponse>()
            .add_systems(Update, collect_requests.in_set(InspectProbeUpdateSet))
            .add_systems(Last, collect.in_set(InspectProbeSet::Collect));
    }
}

#[derive(Message, Clone)]
pub struct InspectRuntimesRequest {
    pub correlation_id: u64,
}

#[derive(Message, Clone)]
pub struct InspectRuntimesResponse {
    pub correlation_id: u64,
    pub runtimes: Vec<RuntimeTargetRow>,
}

#[derive(Message, Clone)]
pub struct InspectGraphRequest {
    pub correlation_id: u64,
}

#[derive(Message, Clone)]
pub struct InspectGraphResponse {
    pub correlation_id: u64,
    pub graph: PluginGraphSnapshot,
}

#[derive(Clone, Copy)]
pub struct SourcePath<'a>(pub &'a str);

impl SourcePath<'_> {
    pub fn from_type_name(self) -> Option<String> {
        let crate_name = self.crate_name();
        SourcePath(&crate_name).from_crate()
    }

    pub fn from_crate(self) -> Option<String> {
        let crate_name = self.0;
        if !crate_name.starts_with("vmux_") {
            return None;
        }
        let bucket = match crate_name {
            "vmux_cli" | "vmux_desktop" | "vmux_mobile" => "crates/product/app",
            "vmux_app" | "vmux_browser" | "vmux_mcp" | "vmux_process" | "vmux_tui"
            | "vmux_tui_core" | "vmux_vm" => "crates/product",
            "vmux_api" | "vmux_artifact" | "vmux_capture" | "vmux_channel" | "vmux_clipboard"
            | "vmux_ecs" | "vmux_feature" | "vmux_flex" | "vmux_git" | "vmux_http"
            | "vmux_inspect" | "vmux_job" | "vmux_lsp" | "vmux_macro" | "vmux_markdown"
            | "vmux_menu" | "vmux_nav" | "vmux_page" | "vmux_path" | "vmux_profile"
            | "vmux_project" | "vmux_qr" | "vmux_quic" | "vmux_runner" | "vmux_sdk"
            | "vmux_spawn" | "vmux_store" | "vmux_syntax" | "vmux_task" | "vmux_test"
            | "vmux_time" | "vmux_transport" | "vmux_tray" | "vmux_tui_dom" | "vmux_ui"
            | "vmux_update" | "vmux_watch" | "vmux_window" => "crates/sdk",
            _ => "crates/product/feature",
        };
        let dir = if crate_name == "vmux_tui_core" {
            "vmux_tui"
        } else {
            crate_name
        };
        Some(format!("{bucket}/{dir}/src/lib.rs"))
    }

    fn crate_name(self) -> String {
        let trimmed = self.0.trim().trim_start_matches("crate::");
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
        let runtime_reqs: Vec<InspectRuntimesRequest> = world
            .resource_mut::<bevy_ecs::message::Messages<InspectRuntimesRequest>>()
            .drain()
            .collect();
        let graph_reqs: Vec<InspectGraphRequest> = world
            .resource_mut::<bevy_ecs::message::Messages<InspectGraphRequest>>()
            .drain()
            .collect();
        let active_watchers = self.0
            && world
                .get_resource::<InspectWatchers>()
                .is_some_and(|watchers| watchers.count > 0);
        let dirty_subs: Vec<Entity> = if active_watchers {
            let mut query = world.query::<(Entity, &InspectSubscription)>();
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

        let runtimes = ReadRuntimes.apply(world).unwrap();
        for req in runtime_reqs {
            world.write_message(InspectRuntimesResponse {
                correlation_id: req.correlation_id,
                runtimes: runtimes.clone(),
            });
        }

        if !graph_reqs.is_empty() || !dirty_subs.is_empty() {
            let graph = ReadGraph {
                runtimes: runtimes.clone(),
            }
            .apply(world)
            .unwrap();
            for req in graph_reqs {
                world.write_message(InspectGraphResponse {
                    correlation_id: req.correlation_id,
                    graph: graph.clone(),
                });
            }
            for entity in dirty_subs {
                if let Some(mut proj) = world.get_mut::<InspectProjection>(entity) {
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
        let profile = FindProfile.apply(world).unwrap();
        let manifests = CollectManifests.apply(world).unwrap();
        let catalog = world
            .get_resource::<PluginGraphCatalog>()
            .map(|catalog| catalog.entries.clone())
            .unwrap_or_default();

        let mut rows: BTreeMap<String, PluginDescriptorRow> = BTreeMap::new();
        for entry in &catalog {
            let row = DeclaredRowBuilder(entry).build(&manifests);
            rows.insert(row.id.clone(), row);
        }
        for (owner, manifest) in &manifests {
            let id = manifest
                .metadata
                .as_ref()
                .map(|meta| meta.id.clone())
                .unwrap_or_else(|| SourcePath(owner).crate_name());
            if rows
                .values()
                .any(|row| row.crate_name == id || row.id == id)
            {
                continue;
            }
            let row = ManifestRowBuilder { owner, manifest }.build(id);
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
                .get_resource::<crate::MutationPolicy>()
                .is_none_or(|policy| policy.build_enabled);
        for archetype in world.archetypes().iter() {
            for entry in archetype.entities() {
                if let Some(profile) = world.get::<Profile>(entry.id()) {
                    let mut capabilities = vmux_feature::manifest::ProfileOps(profile)
                        .capabilities()
                        .to_vec();
                    let mut permissions = vmux_feature::manifest::ProfileOps(profile)
                        .permissions()
                        .to_vec();
                    if !allow_mutate {
                        capabilities.retain(|cap| cap != crate::INSPECT_MUTATE_PERMISSION);
                        permissions.retain(|perm| perm != crate::INSPECT_MUTATE_PERMISSION);
                    }
                    return Ok(CompositionProfileView {
                        target: vmux_feature::manifest::ProfileOps(profile)
                            .target()
                            .to_string(),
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

#[derive(Clone, Copy)]
struct DeclaredRowBuilder<'a>(&'a DeclaredPlugin);

impl DeclaredRowBuilder<'_> {
    fn build(self, manifests: &[(String, FeatureManifest)]) -> PluginDescriptorRow {
        let entry = self.0;
        let primary_plugin = entry.plugins.first().copied().unwrap_or(entry.option);
        let cleaned = primary_plugin.replace(' ', "");
        let crate_name = SourcePath(&cleaned).crate_name();
        let matched = manifests.iter().find(|(owner, _)| {
            SourcePath(owner).crate_name() == crate_name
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

        let source_file = SourcePath(&crate_name)
            .from_crate()
            .unwrap_or_else(|| entry.source_file.to_string());
        let source_line = if source_file == entry.source_file {
            entry.source_line
        } else {
            1
        };
        let label = PluginLabel {
            crate_name: &crate_name,
            option: entry.option,
        };

        PluginDescriptorRow {
            id: entry.option.to_string(),
            name: label.display_name(),
            type_name: cleaned,
            adapter_role: label.role(&provides),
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
        }
    }
}

#[derive(Clone, Copy)]
struct ManifestRowBuilder<'a> {
    owner: &'a str,
    manifest: &'a FeatureManifest,
}

impl ManifestRowBuilder<'_> {
    fn build(self, id: String) -> PluginDescriptorRow {
        let crate_name = SourcePath(self.owner).crate_name();
        let (dependencies, provides, capabilities, permissions, targets) =
            if let Some(meta) = &self.manifest.metadata {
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
        let source_file = SourcePath(&crate_name).from_crate().unwrap_or_default();
        let label = PluginLabel {
            crate_name: &crate_name,
            option: &id,
        };
        PluginDescriptorRow {
            name: label.display_name(),
            adapter_role: label.role(&provides),
            id,
            type_name: self.owner.to_string(),
            crate_name,
            feature_flag: String::new(),
            enabled: true,
            dependencies,
            provides,
            capabilities,
            permissions,
            targets,
            pages: self
                .manifest
                .pages
                .iter()
                .map(|page| page.url.clone())
                .collect(),
            commands: self
                .manifest
                .commands
                .iter()
                .map(|command| command.id.clone())
                .collect(),
            tools: self
                .manifest
                .tools
                .iter()
                .map(|tool| tool.name.clone())
                .collect(),
            source_file,
            source_line: 1,
        }
    }
}

#[derive(Clone, Copy)]
struct PluginLabel<'a> {
    crate_name: &'a str,
    option: &'a str,
}

impl PluginLabel<'_> {
    fn role(self, provides: &[String]) -> AdapterRole {
        if matches!(
            self.crate_name,
            "vmux_ecs" | "vmux_job" | "vmux_flex" | "vmux_inspect" | "vmux_app"
        ) || matches!(self.option, "ecs" | "jobs" | "flex" | "inspect")
        {
            return AdapterRole::Core;
        }
        if matches!(
            self.crate_name,
            "vmux_window" | "vmux_menu" | "vmux_tray" | "vmux_desktop" | "vmux_mobile"
        ) || self.option.contains("native")
            || self.option.contains("mobile")
        {
            return AdapterRole::Platform;
        }
        if !provides.is_empty()
            || self.option.contains("runtime")
            || self.option.contains("service")
            || self.option.contains("daemon")
            || self.option.contains("remote")
        {
            return AdapterRole::Adapter;
        }
        AdapterRole::Feature
    }

    fn display_name(self) -> String {
        let mut out = String::new();
        for (idx, part) in self.option.split(['_', '-', '.']).enumerate() {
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
            self.option.to_string()
        } else {
            out
        }
    }
}

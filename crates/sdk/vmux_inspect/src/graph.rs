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
            .add_systems(Update, collect.in_set(InspectProbeUpdateSet))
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

pub fn source_for_type_name(type_name: &str) -> Option<String> {
    let crate_name = crate_from_type_name(type_name);
    source_for_crate(&crate_name)
}

pub fn source_for_crate(crate_name: &str) -> Option<String> {
    if !crate_name.starts_with("vmux_") {
        return None;
    }
    let bucket = match crate_name {
        "vmux_cli" | "vmux_desktop" | "vmux_mobile" => "crates/product/app",
        "vmux_app" | "vmux_browser" | "vmux_mcp" | "vmux_process" | "vmux_tui"
        | "vmux_tui_core" | "vmux_vm" => "crates/product",
        "vmux_api" | "vmux_artifact" | "vmux_capture" | "vmux_channel" | "vmux_clipboard"
        | "vmux_ecs" | "vmux_feature" | "vmux_flex" | "vmux_git" | "vmux_http" | "vmux_inspect"
        | "vmux_job" | "vmux_lsp" | "vmux_macro" | "vmux_markdown" | "vmux_menu" | "vmux_nav"
        | "vmux_page" | "vmux_path" | "vmux_profile" | "vmux_project" | "vmux_qr" | "vmux_quic"
        | "vmux_runner" | "vmux_sdk" | "vmux_spawn" | "vmux_store" | "vmux_syntax"
        | "vmux_task" | "vmux_test" | "vmux_time" | "vmux_transport" | "vmux_tray"
        | "vmux_tui_dom" | "vmux_ui" | "vmux_update" | "vmux_watch" | "vmux_window" => "crates/sdk",
        _ => "crates/product/feature",
    };
    let dir = if crate_name == "vmux_tui_core" {
        "vmux_tui"
    } else {
        crate_name
    };
    Some(format!("{bucket}/{dir}/src/lib.rs"))
}

fn collect(world: &mut World) {
    let runtime_reqs: Vec<InspectRuntimesRequest> = world
        .resource_mut::<bevy_ecs::message::Messages<InspectRuntimesRequest>>()
        .drain()
        .collect();
    let graph_reqs: Vec<InspectGraphRequest> = world
        .resource_mut::<bevy_ecs::message::Messages<InspectGraphRequest>>()
        .drain()
        .collect();
    let active_watchers = world
        .get_resource::<InspectWatchers>()
        .is_some_and(|w| w.count > 0);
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

    let runtimes = read_runtimes(world);
    for req in runtime_reqs {
        world.write_message(InspectRuntimesResponse {
            correlation_id: req.correlation_id,
            runtimes: runtimes.clone(),
        });
    }

    if !graph_reqs.is_empty() || !dirty_subs.is_empty() {
        let graph = read_graph(world, &runtimes);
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

fn read_runtimes(world: &mut World) -> Vec<RuntimeTargetRow> {
    let mut query = world.query::<&RuntimeIdentity>();
    query.iter(world).map(RuntimeTargetRow::from).collect()
}

fn read_graph(world: &World, runtimes: &[RuntimeTargetRow]) -> PluginGraphSnapshot {
    let runtime_id = runtimes
        .first()
        .map(|row| row.id.clone())
        .unwrap_or_else(|| format!("desktop-{}", std::process::id()));
    let profile = find_profile(world);
    let manifests = collect_manifests(world);
    let catalog = world
        .get_resource::<PluginGraphCatalog>()
        .map(|catalog| catalog.entries.as_slice())
        .unwrap_or(&[]);

    let mut rows: BTreeMap<String, PluginDescriptorRow> = BTreeMap::new();
    for entry in catalog {
        let row = row_from_declared(entry, &manifests);
        rows.insert(row.id.clone(), row);
    }
    for (owner, manifest) in &manifests {
        let id = manifest
            .metadata
            .as_ref()
            .map(|meta| meta.id.clone())
            .unwrap_or_else(|| crate_from_type_name(owner));
        if rows
            .values()
            .any(|row| row.crate_name == id || row.id == id)
        {
            continue;
        }
        let row = row_from_manifest(id, owner, manifest);
        rows.insert(row.id.clone(), row);
    }

    let plugins: Vec<PluginDescriptorRow> = rows.into_values().collect();
    let installed_count = plugins.iter().filter(|plugin| plugin.enabled).count() as u32;
    let declared_count = plugins.len() as u32;

    PluginGraphSnapshot {
        runtime_id,
        profile,
        plugins,
        installed_count,
        declared_count,
    }
}

fn find_profile(world: &World) -> CompositionProfileView {
    let allow_mutate = crate::mutation_build_enabled()
        && world
            .get_resource::<crate::MutationPolicy>()
            .is_none_or(|policy| policy.build_enabled);
    for archetype in world.archetypes().iter() {
        for entry in archetype.entities() {
            if let Some(profile) = world.get::<Profile>(entry.id()) {
                let mut capabilities = profile.capabilities().to_vec();
                let mut permissions = profile.permissions().to_vec();
                if !allow_mutate {
                    capabilities.retain(|cap| cap != crate::INSPECT_MUTATE_PERMISSION);
                    permissions.retain(|perm| perm != crate::INSPECT_MUTATE_PERMISSION);
                }
                return CompositionProfileView {
                    target: profile.target().to_string(),
                    capabilities,
                    permissions,
                };
            }
        }
    }
    CompositionProfileView {
        target: "desktop".to_string(),
        capabilities: Vec::new(),
        permissions: Vec::new(),
    }
}

fn collect_manifests(world: &World) -> Vec<(String, FeatureManifest)> {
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
    manifests
}

fn row_from_declared(
    entry: &DeclaredPlugin,
    manifests: &[(String, FeatureManifest)],
) -> PluginDescriptorRow {
    let primary_plugin = entry.plugins.first().copied().unwrap_or(entry.option);
    let cleaned = primary_plugin.replace(' ', "");
    let crate_name = crate_from_type_name(&cleaned);
    let matched = manifests.iter().find(|(owner, _)| {
        crate_from_type_name(owner) == crate_name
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

    let source_file =
        source_for_crate(&crate_name).unwrap_or_else(|| entry.source_file.to_string());
    let source_line = if source_file == entry.source_file {
        entry.source_line
    } else {
        1
    };

    PluginDescriptorRow {
        id: entry.option.to_string(),
        name: display_name(entry.option),
        type_name: cleaned,
        adapter_role: classify_role(&crate_name, entry.option, &provides),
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

fn row_from_manifest(id: String, owner: &str, manifest: &FeatureManifest) -> PluginDescriptorRow {
    let crate_name = crate_from_type_name(owner);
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
    let source_file = source_for_crate(&crate_name).unwrap_or_default();
    PluginDescriptorRow {
        name: display_name(&id),
        adapter_role: classify_role(&crate_name, &id, &provides),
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
    }
}

fn crate_from_type_name(name: &str) -> String {
    let trimmed = name.trim().trim_start_matches("crate::");
    trimmed
        .split("::")
        .next()
        .unwrap_or(trimmed)
        .split('<')
        .next()
        .unwrap_or(trimmed)
        .to_string()
}

fn classify_role(crate_name: &str, option: &str, provides: &[String]) -> AdapterRole {
    if matches!(
        crate_name,
        "vmux_ecs" | "vmux_job" | "vmux_flex" | "vmux_inspect" | "vmux_app"
    ) || matches!(option, "ecs" | "jobs" | "flex" | "inspect")
    {
        return AdapterRole::Core;
    }
    if matches!(
        crate_name,
        "vmux_window" | "vmux_menu" | "vmux_tray" | "vmux_desktop" | "vmux_mobile"
    ) || option.contains("native")
        || option.contains("mobile")
    {
        return AdapterRole::Platform;
    }
    if !provides.is_empty()
        || option.contains("runtime")
        || option.contains("service")
        || option.contains("daemon")
        || option.contains("remote")
    {
        return AdapterRole::Adapter;
    }
    AdapterRole::Feature
}

fn display_name(option: &str) -> String {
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
        option.to_string()
    } else {
        out
    }
}

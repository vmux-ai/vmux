use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::str;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{EntityTarget, OperationBundle, OperationRetained, OperationState};
use vmux_job::WorkerTaskFailed;

use vmux_tool::io::{ReadFile, ReadFileOutcome};
use vmux_tool::observation::{
    Accepted, Detail, Diagnostics, Finished, Icon, Id, Item, Managed, Observation,
    ObserveProviderRequest, ObservedTool, Operations, Status as ObservedStatus, Version,
};
use vmux_tool::state::{OperationKind, Status};
use vmux_tool::tool_inventory::{Manifest, Scan};
use vmux_tool::{ProviderId, Store, ToolTaskSet};

use crate::mcp_config::{ConfigFile, LayerInput, ResolvedServer};
use crate::{ConfigDocument, ServerManifest};

pub(crate) struct McpInventoryPlugin;

impl Plugin for McpInventoryPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(observe).add_systems(
            Update,
            (read, decode, publish).chain().in_set(ToolTaskSet::Start),
        );
    }
}

#[derive(Component)]
struct Observing;

#[derive(Component)]
struct Source(PathBuf);

#[derive(Component)]
struct SourceFile;

#[derive(Component)]
struct GlobalConfigFile;

#[derive(Component)]
struct GlobalConfig(ConfigFile);

#[derive(Component)]
struct SourceDone;

#[derive(Component)]
struct ParsedDocument(ConfigDocument);

fn observe(
    trigger: On<ObserveProviderRequest>,
    providers: Query<&ProviderId>,
    observations: Query<(&ChildOf, &OperationState), With<Observation>>,
    scans: Query<&Store, With<Scan>>,
    mut commands: Commands,
) {
    let request = trigger.event();
    if !providers
        .get(request.entity)
        .is_ok_and(|provider| provider.0.0 == "mcp")
    {
        return;
    }
    let Ok((parent, state)) = observations.get(request.observation) else {
        return;
    };
    if *state != OperationState::Running {
        return;
    }
    let Ok(store) = scans.get(parent.parent()) else {
        return;
    };
    commands
        .entity(request.observation)
        .insert((Accepted, Observing, Diagnostics::default()));
    let global_path = store.paths.config_dir.join("mcp.ron");
    commands.spawn((
        Name::new("Vmux MCP configuration"),
        OperationBundle::named("tool.mcp.observe").running(),
        OperationRetained,
        ChildOf(request.observation),
        EntityTarget::<Observation>::new(request.observation),
        Source(global_path.clone()),
        SourceFile,
        GlobalConfigFile,
        ReadFile {
            path: global_path,
            limit: 1024 * 1024,
        },
    ));
    for path in [
        ".codex/config.toml",
        ".claude.json",
        ".vibe/config.toml",
        ".gemini/settings.json",
        ".mcp.json",
    ] {
        let path = store.paths.home.join(path);
        commands.spawn((
            Name::new("MCP configuration source"),
            OperationBundle::named("tool.mcp.observe").running(),
            OperationRetained,
            ChildOf(request.observation),
            EntityTarget::<Observation>::new(request.observation),
            Source(path.clone()),
            SourceFile,
            ReadFile {
                path,
                limit: 1024 * 1024,
            },
        ));
    }
}

fn read(
    sources: Query<
        (
            Entity,
            &Source,
            &ChildOf,
            &OperationState,
            Option<&ReadFileOutcome>,
            Option<&WorkerTaskFailed<ReadFileOutcome>>,
            Has<GlobalConfigFile>,
        ),
        (
            Without<SourceDone>,
            Or<(
                With<ReadFileOutcome>,
                With<WorkerTaskFailed<ReadFileOutcome>>,
            )>,
        ),
    >,
    mut diagnostics: Query<&mut Diagnostics>,
    mut commands: Commands,
) {
    for (entity, source, parent, state, outcome, failed, is_global) in &sources {
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(ReadFileOutcome, WorkerTaskFailed<ReadFileOutcome>)>();
        let bytes = match (outcome, failed) {
            (Some(ReadFileOutcome(Ok(bytes))), _) => Ok(bytes.0.as_deref()),
            (Some(ReadFileOutcome(Err(error))), _) => Err(error.clone()),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        if is_global {
            let parsed = bytes.and_then(|bytes| match bytes {
                Some(bytes) => str::from_utf8(bytes)
                    .map_err(|error| error.to_string())
                    .and_then(|text| ConfigFile::try_from(text).map_err(|error| error.to_string()))
                    .map(Some),
                None => Ok(None),
            });
            commands
                .entity(entity)
                .insert((SourceDone, OperationState::Succeeded));
            match parsed {
                Ok(Some(config)) => {
                    commands
                        .entity(parent.parent())
                        .insert(GlobalConfig(config));
                }
                Ok(None) => {}
                Err(error) => {
                    if let Ok(mut diagnostics) = diagnostics.get_mut(parent.parent()) {
                        diagnostics
                            .0
                            .push(format!("MCP Servers: {}: {error}", source.0.display()));
                    }
                }
            }
            continue;
        }
        let result = bytes.and_then(|bytes| match bytes {
            Some(bytes) => str::from_utf8(bytes)
                .map_err(|error| error.to_string())
                .and_then(|text| ConfigDocument::try_from(text).map_err(|error| error.to_string()))
                .map(Some),
            None => Ok(None),
        });
        match result {
            Ok(Some(document)) => {
                commands.entity(entity).insert(ParsedDocument(document));
            }
            Ok(None) => {
                commands
                    .entity(entity)
                    .insert((SourceDone, OperationState::Succeeded));
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert((SourceDone, OperationState::Succeeded));
                if let Ok(mut diagnostics) = diagnostics.get_mut(parent.parent()) {
                    diagnostics
                        .0
                        .push(format!("MCP Servers: {}: {error}", source.0.display()));
                }
            }
        }
    }
}

fn decode(
    sources: Query<
        (Entity, &Source, &ChildOf, &OperationState, &ParsedDocument),
        Without<SourceDone>,
    >,
    mut diagnostics: Query<&mut Diagnostics>,
    mut commands: Commands,
) {
    for (entity, source, parent, state, document) in &sources {
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<ParsedDocument>()
            .insert((SourceDone, OperationState::Succeeded));
        let entries = match Vec::<(String, serde_json::Value)>::try_from(&document.0) {
            Ok(entries) => entries,
            Err(error) => {
                if let Ok(mut diagnostics) = diagnostics.get_mut(parent.parent()) {
                    diagnostics
                        .0
                        .push(format!("MCP Servers: {}: {error}", source.0.display()));
                }
                continue;
            }
        };
        let mut definitions = BTreeMap::new();
        let mut failed = false;
        for (name, value) in entries {
            if name == "vmux"
                || value.get("enabled").and_then(serde_json::Value::as_bool) == Some(false)
            {
                continue;
            }
            match ServerManifest::try_from(&value) {
                Ok(definition) => {
                    definitions.insert(name, definition);
                }
                Err(error) => {
                    if let Ok(mut diagnostics) = diagnostics.get_mut(parent.parent()) {
                        diagnostics
                            .0
                            .push(format!("MCP Servers: {}: {error}", source.0.display()));
                    }
                    failed = true;
                    break;
                }
            }
        }
        if failed {
            continue;
        }
        for (name, definition) in definitions {
            commands.spawn((
                Id(name.clone()),
                Name::new(name),
                definition,
                Source(source.0.clone()),
                ChildOf(parent.parent()),
            ));
        }
    }
}

fn publish(
    observations: Query<
        (Entity, &ChildOf, &OperationState, Option<&GlobalConfig>),
        (With<Observing>, Without<Finished>),
    >,
    sources: Query<(&ChildOf, Has<SourceDone>), With<SourceFile>>,
    definitions: Query<(&Id, &ServerManifest, &Source, &ChildOf)>,
    manifests: Query<&Manifest>,
    mut commands: Commands,
) {
    for (entity, parent, state, global) in &observations {
        if *state != OperationState::Running
            || sources
                .iter()
                .any(|(owner, done)| owner.parent() == entity && !done)
        {
            continue;
        }
        let _ = manifests.get(parent.parent());
        let layer = LayerInput {
            global: global.map(|c| c.0.clone()).unwrap_or_default(),
            ..Default::default()
        };
        let managed_servers: BTreeMap<_, _> = Vec::<ResolvedServer>::from(&layer)
            .into_iter()
            .map(|server| (server.id.clone(), server))
            .collect();
        let mut names: BTreeSet<String> = managed_servers.keys().cloned().collect();
        names.extend(
            definitions
                .iter()
                .filter(|(_, _, _, owner)| owner.parent() == entity)
                .map(|(id, _, _, _)| id.0.clone()),
        );
        for name in names {
            let (mut external, mut paths, mut conflict) = (None, Vec::new(), false);
            for (id, definition, source, owner) in &definitions {
                if owner.parent() == entity && id.0 == name {
                    conflict |= external.is_some_and(|first| first != definition);
                    external.get_or_insert(definition);
                    paths.push(source.0.to_string_lossy().into_owned());
                }
            }
            let sources_text = paths.join(", ");
            let (subtitle, detail, status, ops, managed) =
                if let Some(s) = managed_servers.get(&name) {
                    let status = match (conflict, s.enabled) {
                        (true, _) => Status::Conflict,
                        (_, true) => Status::Installed,
                        _ => Status::Available,
                    };
                    let (kind, src) = (<&str>::from(&s.spec), <&str>::from(s.source));
                    let target = String::from(&s.spec);
                    let mut detail = format!("{kind} · {src}");
                    if !target.is_empty() {
                        detail.push_str(&format!(" · {target}"));
                    }
                    detail.push_str(match (s.trusted, s.enabled) {
                        (false, _) => " · untrusted",
                        (true, false) => " · disabled",
                        (true, true) => "",
                    });
                    if conflict {
                        detail.push_str(&format!(" · conflicts in {sources_text}"));
                    } else if !sources_text.is_empty() {
                        detail.push_str(&format!(" · also in {sources_text}"));
                    }
                    let ops = vec![OperationKind::Forget];
                    (Some(String::from(s)), detail, status, ops, true)
                } else if let Some(definition) = external {
                    let transport = format!("{:?}", definition.transport).to_ascii_lowercase();
                    let detail = if conflict {
                        format!("Conflicting definitions in {sources_text}")
                    } else {
                        format!("{transport} · configured in {sources_text}")
                    };
                    let status = if conflict {
                        Status::Conflict
                    } else {
                        Status::Installed
                    };
                    (None, detail, status, Vec::new(), false)
                } else {
                    continue;
                };
            let tool = ObservedTool {
                id: Id(name.clone()),
                name: Name::new(name),
                version: Version(subtitle),
                icon: Icon(None),
                detail: Detail(detail),
                status: ObservedStatus(status),
                operations: Operations(ops),
                item: Item,
            };
            let mut item = commands.spawn((tool, ChildOf(entity)));
            if managed {
                item.insert(Managed);
            }
        }
        commands.entity(entity).insert(Finished { error: None });
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::thread;
    use std::time::{Duration, Instant};

    use vmux_tool::catalog::{Catalog, Item as CatalogItem, ItemData};
    use vmux_tool::observation::Handler;
    use vmux_tool::state::{Item as StateItem, Provider, ToolsSnapshot};
    use vmux_tool::tool_inventory::{RefreshRequest, Registry, Sequence};

    use super::*;

    #[test]
    fn source_definitions_merge_conflicts_without_mutating_managed_configuration() {
        let directory = tempfile::tempdir().unwrap();
        let home = directory.path().join("home");
        fs::create_dir_all(home.join(".gemini")).unwrap();
        fs::create_dir_all(home.join(".vibe")).unwrap();
        fs::create_dir_all(home.join(".codex")).unwrap();
        fs::write(home.join(".claude.json"),
            r#"{"mcpServers":{"shared":{"url":"https://example.com/one"},"external":{"command":"server"},"vmux":{},"disabled":{"enabled":false}}}"#).unwrap();
        fs::write(
            home.join(".gemini/settings.json"),
            r#"{"mcpServers":{"shared":{"url":"https://example.com/two"}}}"#,
        )
        .unwrap();
        fs::write(home.join(".codex/config.toml"),
            "[mcp_servers.docs]\nurl = 'https://example.com/mcp'\nbearer_token_env_var = 'DOCS_TOKEN'\n[mcp_servers.local]\ncommand = 'npx'\nargs = ['-y', 'server']\n[mcp_servers.local.env]\nMODE = 'local'\n").unwrap();
        fs::write(home.join(".vibe/config.toml"),
            "[[mcp_servers]]\nname = 'figma'\ntransport = 'http'\nurl = 'https://example.com/figma'\n[[mcp_servers]]\nname = 'vmux'\n[[mcp_servers]]\nname = 'disabled'\nenabled = false\n").unwrap();
        fs::write(
            home.join(".mcp.json"),
            r#"{"mcpServers":{"a-partial":{"command":"server"},"z-invalid":{"type":"http"}}}"#,
        )
        .unwrap();
        let store = Store::from((directory.path().join("config"), home));
        fs::create_dir_all(store.paths.config_dir.join("tools")).unwrap();
        let original = "(\n  version: 1,\n  servers: {\n    \"managed\": Define(Http(\n      url: \"https://example.com/managed\",\n    )),\n  },\n)\n";
        fs::write(store.paths.config_dir.join("mcp.ron"), original).unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_job::JobsPlugin,
            vmux_tool::ToolRuntimePlugin,
            crate::mcp::McpToolPlugin,
        ));
        let registry = app
            .world_mut()
            .spawn((
                Registry::default(),
                Catalog::default(),
                store.clone(),
                vmux_tool::ToolsManifest::default(),
                Sequence::default(),
            ))
            .id();
        app.world_mut()
            .spawn((ProviderId(Provider::new("mcp")), Handler));
        app.world_mut().trigger(RefreshRequest {
            entity: registry,
            refresh_catalogs: false,
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        while !app.world().get::<Catalog>(registry).unwrap().loaded {
            app.update();
            assert!(Instant::now() < deadline, "MCP observations did not drain");
            thread::sleep(Duration::from_millis(2));
        }
        let mut query = app
            .world_mut()
            .query_filtered::<ItemData, With<CatalogItem>>();
        let collected: Vec<(u32, StateItem)> = query
            .iter(app.world())
            .filter(|row| row.parent.parent() == registry)
            .map(|row| {
                (
                    row.order.0,
                    StateItem::from((
                        row.provider,
                        row.id,
                        row.name,
                        row.version,
                        row.icon,
                        row.detail,
                        row.status,
                        row.operations,
                        row.managed,
                    )),
                )
            })
            .collect();
        let catalog = app.world().get::<Catalog>(registry).unwrap();
        let snapshot = ToolsSnapshot::from((catalog, collected.as_slice()));
        let items = &snapshot.categories[0].items;
        assert_eq!(
            items
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            ["docs", "external", "figma", "local", "managed", "shared"]
        );
        assert!(!items[1].managed);
        assert!(items[1].operations.is_empty());
        assert!(items[4].managed);
        assert_eq!(items[4].operations, [OperationKind::Forget]);
        assert_eq!(items[5].status, Status::Conflict);
        assert_eq!(snapshot.conflicts, 1);
        assert!(snapshot.error.contains(".mcp.json"));
        assert_eq!(
            fs::read_to_string(store.paths.config_dir.join("mcp.ron")).unwrap(),
            original
        );
        assert!(vmux_tool::Lease::try_from(&store.execution).is_ok());
    }
}

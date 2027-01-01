#[cfg(feature = "ui")]
use std::collections::BTreeMap;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{ChildOf, Commands, Component, Entity, Name, On, Query, With};
use vmux_api::command_bar::CommandBarResultItem;
#[cfg(feature = "ui")]
use vmux_api::command_bar::OpenRequest;
use vmux_api::mcp::{McpServerRequest, McpServerStatus};
#[cfg(feature = "ui")]
use vmux_api::{BuiltinIcon, CanonicalRoute, PageIcon, VmuxRoute};
use vmux_ecs::UiEvent;
#[cfg(feature = "ui")]
use vmux_ecs::page::PageManifest;
#[cfg(feature = "ui")]
use vmux_manifest::manifest::FeatureManifest;
use vmux_manifest::{CommandBarContribution, CommandBarQueryChanged, ContributionActivated};
#[cfg(feature = "ui")]
use vmux_ui::i18n::translate;

use crate::connection::{McpServersSnapshot, McpSnapshotRequest};

pub(crate) struct CommandBarPlugin;

impl Plugin for CommandBarPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(query)
            .add_observer(receive)
            .add_observer(activate);
        #[cfg(feature = "ui")]
        app.add_observer(routes).add_observer(open_route);
    }
}

#[cfg(feature = "ui")]
#[derive(Component)]
struct RouteContribution;

#[cfg(feature = "ui")]
fn routes(
    trigger: On<CommandBarQueryChanged>,
    manifests: Query<&FeatureManifest>,
    pages: Query<&PageManifest>,
    existing: Query<(Entity, &ChildOf), With<RouteContribution>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    for (entity, parent) in &existing {
        if parent.parent() == event.target {
            commands.entity(entity).despawn();
        }
    }
    if event.picker.is_some() {
        return;
    }
    let query = event.query.trim();
    let root = VmuxRoute::TOOLS_ROOT.trim_end_matches('/');
    let lower = query.to_lowercase();
    let filter = if let Some(rest) = lower.strip_prefix(root) {
        if !rest.is_empty() && !rest.starts_with('/') {
            return;
        }
        rest.trim_matches('/').to_string()
    } else if lower.contains("://") || lower.starts_with('/') || lower.is_empty() {
        return;
    } else if lower == "tools" || lower == translate("tools-title").to_lowercase() {
        String::new()
    } else if let Some(rest) = lower.strip_prefix("tools ") {
        rest.trim().to_string()
    } else {
        lower
    };
    let mut categories = BTreeMap::new();
    for manifest in &manifests {
        for provider in &manifest.tool_providers {
            if provider.route.is_empty() || categories.contains_key(&provider.route) {
                continue;
            }
            let label = if provider.route_title_message_id.is_empty() {
                if provider.route_title.is_empty() {
                    provider.title.clone()
                } else {
                    provider.route_title.clone()
                }
            } else {
                translate(&provider.route_title_message_id)
            };
            categories.insert(provider.route.clone(), (label, provider.rank));
        }
    }
    categories
        .entry("connectors".to_string())
        .or_insert((translate("connectors-title"), 45));
    categories
        .entry("extensions".to_string())
        .or_insert((translate("extensions-title"), 100));
    for (route, (label, rank)) in categories {
        if !filter.is_empty()
            && !route.to_ascii_lowercase().contains(&filter)
            && !label.to_lowercase().contains(&filter)
        {
            continue;
        }
        let url = format!("{}{route}", VmuxRoute::TOOLS_ROOT);
        if filter.is_empty()
            && pages.iter().any(|page| {
                page.command_bar
                    && VmuxRoute::try_from(page.url)
                        .ok()
                        .map(|route| VmuxRoute::from(CanonicalRoute(&route)).to_string())
                        .unwrap_or_else(|| page.url.to_string())
                        == url
            })
        {
            continue;
        }
        commands.spawn((
            Name::new(format!("Tools category: {route}")),
            RouteContribution,
            ChildOf(event.target),
            CommandBarContribution {
                row: CommandBarResultItem {
                    key: format!("tools-route:{route}"),
                    title: format!("{} / {label}", translate("tools-title")),
                    subtitle: url.clone(),
                    url: url.clone(),
                    icon: PageIcon::Builtin(BuiltinIcon::Toolbox),
                    ..Default::default()
                },
                value: url,
                rank,
                close: true,
                pre_filtered: true,
                ..Default::default()
            },
        ));
    }
}

#[cfg(feature = "ui")]
fn open_route(
    trigger: On<ContributionActivated>,
    routes: Query<&CommandBarContribution, With<RouteContribution>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let Ok(route) = routes.get(event.target) else {
        return;
    };
    commands.trigger(UiEvent {
        page: event.webview,
        payload: OpenRequest {
            value: route.value.clone(),
            open: event.open,
        },
    });
}

#[derive(Component)]
struct McpContribution(String);

#[derive(Component)]
struct McpCommandBar(String);

fn query(
    trigger: On<CommandBarQueryChanged>,
    existing: Query<(Entity, &ChildOf), With<McpContribution>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    for (entity, parent) in &existing {
        if parent.parent() == event.target {
            commands.entity(entity).despawn();
        }
    }
    let trimmed = event.query.trim();
    let filter = trimmed
        .strip_prefix("/connectors")
        .or_else(|| trimmed.strip_prefix("/mcp"))
        .and_then(|rest| {
            if rest.is_empty() {
                Some("")
            } else {
                rest.chars()
                    .next()?
                    .is_whitespace()
                    .then(|| rest.trim_start())
            }
        });
    let Some(filter) = filter else {
        commands.entity(event.target).remove::<McpCommandBar>();
        return;
    };
    commands
        .entity(event.target)
        .insert(McpCommandBar(filter.to_string()));
    commands.trigger(McpSnapshotRequest {
        target: event.target,
    });
}

fn receive(
    trigger: On<McpServersSnapshot>,
    active: Query<&McpCommandBar>,
    existing: Query<(Entity, &ChildOf), With<McpContribution>>,
    mut commands: Commands,
) {
    let snapshot = trigger.event();
    let target = snapshot.target;
    let Ok(active) = active.get(target) else {
        return;
    };
    for (entity, parent) in &existing {
        if parent.parent() == target {
            commands.entity(entity).despawn();
        }
    }
    let filter = active.0.to_ascii_lowercase();
    for (rank, server) in snapshot
        .servers
        .iter()
        .filter(|server| {
            filter.is_empty()
                || server.id.to_ascii_lowercase().contains(&filter)
                || server.name.to_ascii_lowercase().contains(&filter)
                || server.description.to_ascii_lowercase().contains(&filter)
        })
        .enumerate()
    {
        commands.spawn((
            Name::new(format!("MCP command-bar row: {}", server.id)),
            CommandBarContribution {
                row: CommandBarResultItem {
                    key: server.id.clone(),
                    title: server.name.clone(),
                    subtitle: server.description.clone(),
                    trailing: "\u{21b5}".to_string(),
                    active: server.status == McpServerStatus::Connected,
                    disabled: snapshot.loading || snapshot.has_pending,
                    ..Default::default()
                },
                rank: rank as i32,
                close: false,
                pre_filtered: true,
                ..Default::default()
            },
            McpContribution(server.id.clone()),
            ChildOf(target),
        ));
    }
}

fn activate(
    trigger: On<ContributionActivated>,
    contributions: Query<&McpContribution>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let Ok(contribution) = contributions.get(event.target) else {
        return;
    };
    commands.trigger(UiEvent {
        page: event.webview,
        payload: McpServerRequest {
            id: contribution.0.clone(),
        },
    });
}

#[cfg(all(test, feature = "ui"))]
mod tests {
    use std::collections::BTreeSet;

    use vmux_api::command_bar::OpenId;
    use vmux_api::open_target::OpenTarget;
    use vmux_ecs::page::{PagePlacement, PageReuse};

    use super::*;

    #[derive(Component)]
    struct Opened(OpenRequest);

    fn capture(trigger: On<UiEvent<OpenRequest>>, mut commands: Commands) {
        commands
            .entity(trigger.event().page)
            .insert(Opened(trigger.event().payload.clone()));
    }

    struct Palette {
        app: App,
        view: Entity,
    }

    impl Palette {
        fn create() -> Self {
            let mut app = App::new();
            app.add_plugins(CommandBarPlugin).add_observer(capture);
            let tool_manifest: &'static FeatureManifest = vmux_tool::Feature::MANIFEST.into();
            let mcp_manifest: &'static FeatureManifest = crate::Feature::MANIFEST.into();
            app.world_mut().spawn(tool_manifest.clone());
            app.world_mut().spawn(mcp_manifest.clone());
            app.world_mut().spawn(FeatureManifest::try_from(r#"(
                tool_providers: [
                    (id: "agent", title: "Agents", route_title: "Agents", route: "acp", rank: 0),
                    (id: "language", title: "Language servers", route_title: "Language servers · Éditeurs", route: "lsp", rank: 10),
                ],
            )"#).unwrap());
            let view = app.world_mut().spawn_empty().id();
            Self { app, view }
        }

        fn query(&mut self, query: &str) {
            self.app.world_mut().trigger(CommandBarQueryChanged {
                target: self.view,
                open_id: OpenId(1),
                query: query.into(),
                start: false,
                open: None,
                picker: None,
                numbered: false,
            });
            self.app.world_mut().flush();
        }

        fn urls(&mut self) -> BTreeSet<String> {
            let mut rows = self
                .app
                .world_mut()
                .query_filtered::<(&CommandBarContribution, &ChildOf), With<RouteContribution>>();
            rows.iter(self.app.world())
                .filter(|(_, parent)| parent.parent() == self.view)
                .map(|(row, _)| row.value.clone())
                .collect()
        }

        fn activate(&mut self, url: &str, open: OpenTarget) {
            let mut rows = self.app.world_mut().query_filtered::<(
                Entity,
                &CommandBarContribution,
                &ChildOf,
            ), With<RouteContribution>>();
            let target = rows
                .iter(self.app.world())
                .find(|(_, row, parent)| parent.parent() == self.view && row.value == url)
                .unwrap()
                .0;
            self.app.world_mut().trigger(ContributionActivated {
                target,
                webview: self.view,
                query: String::new(),
                open: Some(open),
            });
            self.app.world_mut().flush();
        }
    }

    #[test]
    fn tools_prefix_offers_each_registered_category_once_and_replaces_stale_rows() {
        let mut palette = Palette::create();
        palette.query("vmux://tools/");
        assert_eq!(
            palette.urls(),
            [
                "acp",
                "lsp",
                "homebrew",
                "npm",
                "connectors",
                "mcp",
                "dotfiles",
                "extensions"
            ]
            .into_iter()
            .map(|route| format!("vmux://tools/{route}"))
            .collect()
        );
        palette.query("vmux://tools/ls");
        assert_eq!(palette.urls(), BTreeSet::from(["vmux://tools/lsp".into()]));
        palette.query("ÉDITEURS");
        assert_eq!(palette.urls(), BTreeSet::from(["vmux://tools/lsp".into()]));
        palette.query("language");
        assert_eq!(palette.urls(), BTreeSet::from(["vmux://tools/lsp".into()]));
        palette.query("https://example.com");
        assert!(palette.urls().is_empty());
    }

    #[test]
    fn chosen_category_preserves_the_requested_open_target() {
        let mut palette = Palette::create();
        palette.query("tools npm");
        for open in [
            OpenTarget::InPlace,
            OpenTarget::InNewStack,
            OpenTarget::InNewTab,
        ] {
            palette.activate("vmux://tools/npm", open);
            let opened = palette.app.world().get::<Opened>(palette.view).unwrap();
            assert_eq!(opened.0.value, "vmux://tools/npm");
            assert_eq!(opened.0.open, Some(open));
        }
    }

    #[test]
    fn registered_default_page_is_not_duplicated_and_other_contributions_are_preserved() {
        let mut palette = Palette::create();
        palette.app.world_mut().spawn(PageManifest {
            route: VmuxRoute::TOOLS_ROOT,
            url: VmuxRoute::TOOLS_ROOT,
            asset_host: "",
            owns_subtree: true,
            title: "Tools",
            title_message_id: Some("tools-title"),
            replaces_command: None,
            keywords: &[],
            icon: Some(BuiltinIcon::Toolbox),
            command_bar: true,
            startup: false,
            reports_title: true,
            placement: PagePlacement {
                group: "tools",
                reuse: PageReuse::Group,
                ..Default::default()
            },
        });
        let other = palette
            .app
            .world_mut()
            .spawn((CommandBarContribution::default(), ChildOf(palette.view)))
            .id();
        palette.query("vmux://tools/");
        assert!(!palette.urls().contains("vmux://tools/acp"));
        assert!(palette.app.world().get_entity(other).is_ok());
        palette.query("acp");
        assert_eq!(palette.urls(), BTreeSet::from(["vmux://tools/acp".into()]));
    }
}

use bevy_app::prelude::*;
use bevy_ecs::prelude::Commands;
use bevy_ecs::prelude::*;
use vmux_api::command_bar::{CommandBarPage, CommandBarResultItem, CommandBarUiState};
use vmux_ecs::page::PageManifest;
use vmux_manifest::command::{CommandBarState, RegisteredPage};
use vmux_manifest::manifest::FeatureManifest;
use vmux_manifest::{CommandBarContribution, RendersLauncherPanel};

pub(super) use vmux_manifest::command::{
    CommandBarContextSnapshot, CommandBarPagesSnapshot, CommandBarProjectRoots,
    CommandBarWorkDirectory, CommandBarWorkSnapshot, CommandBarWorkspaceSnapshot,
    WriteCommandBarSnapshots,
};

pub(super) struct UiStatePlugin;

impl Plugin for UiStatePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, (spawn, ApplyDeferred, update, contribute).chain())
            .add_plugins(vmux_ecs::UiStatePlugin::<CommandBarUiState>::default())
            .add_systems(PreUpdate, attach);
    }
}

fn spawn(mut commands: Commands) {
    commands.spawn((
        Name::new("Command bar pages"),
        CommandBarPagesSnapshot::default(),
    ));
}

fn contribute(features: Populated<&FeatureManifest>, mut commands: Commands) {
    let mut entries = Vec::new();
    for feature in &features {
        entries.extend(feature.command_bar.iter().cloned());
    }
    entries.sort_by(|left, right| {
        left.rank
            .cmp(&right.rank)
            .then_with(|| left.id.cmp(&right.id))
    });
    entries.dedup_by(|left, right| left.id == right.id);
    for entry in entries {
        commands.spawn((
            Name::new(entry.title.clone()),
            CommandBarContribution {
                row: CommandBarResultItem {
                    key: entry.id,
                    leading: entry.leading,
                    title: entry.title,
                    subtitle: entry.subtitle,
                    detail: entry.detail,
                    trailing: entry.trailing,
                    badge: entry.badge,
                    url: entry.url,
                    ..Default::default()
                },
                title_message_id: entry.title_message_id,
                subtitle_message_id: entry.subtitle_message_id,
                query_prefix: entry.query_prefix,
                value: entry.value,
                keywords: entry.keywords,
                rank: entry.rank,
                close: entry.close,
                ..Default::default()
            },
        ));
    }
}

fn update(manifests: Query<&PageManifest>, mut snapshot: Single<&mut CommandBarPagesSnapshot>) {
    if !snapshot.pages.is_empty() {
        return;
    }
    let mut pages = Vec::new();
    for manifest in &manifests {
        if !manifest.command_bar {
            continue;
        }
        pages.push(RegisteredPage {
            page: CommandBarPage {
                url: vmux_api::VmuxRoute::try_from(manifest.url)
                    .ok()
                    .map(|route| {
                        vmux_api::VmuxRoute::from(vmux_api::CanonicalRoute(&route)).to_string()
                    })
                    .unwrap_or_else(|| manifest.url.to_string()),
                title: manifest.title.to_string(),
                keywords: manifest.keywords.iter().map(|k| k.to_string()).collect(),
                icon: manifest
                    .icon
                    .map(vmux_api::PageIcon::Builtin)
                    .unwrap_or_default(),
                shortcut: String::new(),
                prompt_target: false,
                startup: manifest.startup,
                ..Default::default()
            },
            title_message_id: manifest.title_message_id.map(str::to_string),
            replaces_command: manifest.replaces_command.map(str::to_string),
        });
    }
    pages.sort_by(|a, b| a.page.url.cmp(&b.page.url));
    snapshot.pages = pages;
}

fn attach(
    pages: Populated<Entity, (With<RendersLauncherPanel>, Without<CommandBarState>)>,
    mut commands: Commands,
) {
    for page in &pages {
        commands.entity(page).insert(CommandBarState::default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_ecs::page::PagePlacement;

    #[test]
    fn pages_snapshot_collects_only_command_bar_pages() {
        let mut app = App::new();
        app.add_systems(Update, update);
        app.world_mut().spawn(CommandBarPagesSnapshot::default());
        app.world_mut().spawn(PageManifest {
            route: "vmux://services/",
            url: "vmux://services/",
            asset_host: "services",
            owns_subtree: false,
            title: "Services",
            title_message_id: Some("services-title"),
            replaces_command: Some("service_open"),
            keywords: &["daemon"],
            icon: Some(vmux_api::BuiltinIcon::Settings),
            command_bar: true,
            startup: false,
            reports_title: false,
            placement: PagePlacement::DEFAULT,
        });
        app.world_mut().spawn(PageManifest {
            route: "vmux://layout/",
            url: "vmux://layout/",
            asset_host: "layout",
            owns_subtree: false,
            title: "Layout",
            title_message_id: None,
            replaces_command: None,
            keywords: &[],
            icon: None,
            command_bar: false,
            startup: false,
            reports_title: false,
            placement: PagePlacement::DEFAULT,
        });

        app.update();

        let snapshot = app
            .world()
            .iter_entities()
            .find_map(|entity| entity.get::<CommandBarPagesSnapshot>())
            .unwrap();
        assert_eq!(snapshot.pages.len(), 1);
        assert_eq!(snapshot.pages[0].page.url, "vmux://services/");
        assert_eq!(
            snapshot.pages[0].title_message_id.as_deref(),
            Some("services-title")
        );
        assert_eq!(
            snapshot.pages[0].replaces_command.as_deref(),
            Some("service_open")
        );
    }
}

use bevy::ecs::system::Commands;
use bevy::prelude::*;
use vmux_ecs::store::StoreAppExt;
use vmux_flex::prelude::*;

use super::agent::LayoutAgentPlugin;
use super::command::LayoutRequestPlugin;
use super::projection::LayoutUiProjectionPlugin;
use super::state_source::LayoutStateSourcePlugin;
use super::store::LayoutStorePlugin;
use crate::active_pane::ActivePanePlugin;
use crate::archive::ArchivePlugin;
use crate::bookmark::BookmarkPlugin;
use crate::contract::LayoutContractPlugin;
use crate::host::webview_reveal::WebviewRevealPlugin;
use crate::hosted_page::HostedPagePlugin;
use crate::overlay::LayoutOverlayPlugin;
use crate::page_context::PageContextPlugin;
use crate::pane::PanePlugin;
use crate::presentation::PresentationPlugin;
use crate::side_sheet::SideSheetLayoutPlugin;
use crate::space::SpaceLayoutPlugin;
use crate::stack::StackPlugin;
use crate::tab::TabPlugin;
use crate::toggle::TogglePlugin;
use crate::warm_page::PrewarmPagesPlugin;
use crate::window::WindowLayoutPlugin;
use crate::worktree::WorktreePlugin;
use crate::{Header, LayoutStartupSet, Open, TerminalLayoutSpawnRequest, apply, settings};

#[vmux_page::page]
pub struct LayoutRuntimePlugin;

impl Plugin for LayoutRuntimePlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<crate::LayoutPlugin>() {
            app.add_plugins(crate::LayoutPlugin);
        }
        #[cfg(ui)]
        {
            app.add_plugins((
                crate::ui::LayoutPage::plugin(),
                crate::ui::ErrorPage::plugin(),
            ));
        }
        app.add_systems(Startup, spawn_update_state)
            .add_systems(PreUpdate, sync_annotation_space)
            .add_systems(
                PostUpdate,
                sync_header_visibility.before(LayoutSystems::Layout),
            )
            .add_plugins((
                LayoutContractPlugin,
                LayoutRequestPlugin,
                LayoutAgentPlugin,
                vmux_feature::settings::SettingsSectionPlugin::<settings::LayoutSettings>::default(
                ),
            ))
            .register_stored::<Open>()
            .register_stored::<crate::profile::Profile>()
            .init_resource::<settings::ConfirmCloseSettings>()
            .init_resource::<settings::DefaultShell>()
            .init_resource::<settings::MonospaceFont>()
            .init_resource::<settings::ResolvedLocale>()
            .add_message::<TerminalLayoutSpawnRequest>()
            .add_message::<vmux_ecs::PageOpenRequest>()
            .configure_sets(
                Startup,
                (
                    LayoutStartupSet::Window,
                    LayoutStartupSet::Store,
                    LayoutStartupSet::DefaultTab,
                    LayoutStartupSet::Post,
                )
                    .chain(),
            )
            .add_plugins((
                apply::LayoutApplyPlugin,
                crate::tool::LayoutToolPlugin,
                LayoutStateSourcePlugin,
                LayoutUiProjectionPlugin,
                LayoutOverlayPlugin,
                SpaceLayoutPlugin,
                WindowLayoutPlugin,
                TabPlugin,
                PanePlugin,
                StackPlugin,
                ActivePanePlugin,
                SideSheetLayoutPlugin,
                WorktreePlugin,
            ))
            .add_plugins((
                vmux_ecs::page::PageManifestOps(&Self::manifest()).plugin(),
                vmux_ecs::page::PageManifestOps(&ErrorPage::manifest()).plugin(),
                LayoutStorePlugin,
                PageContextPlugin,
                crate::page_slot::PageSlotPlugin,
                TogglePlugin,
                WebviewRevealPlugin,
                ArchivePlugin,
                PrewarmPagesPlugin,
                HostedPagePlugin,
                BookmarkPlugin,
                vmux_ecs::UiStatePlugin::<crate::state::LayoutUiState>::with_post_update_flush(),
                crate::workspace_snapshot_publish::SnapshotPlugin,
                PresentationPlugin,
            ));
    }
}

fn spawn_update_state(mut commands: Commands) {
    commands.spawn((Name::new("Update state"), crate::UpdateState::default()));
}

fn sync_annotation_space(
    focused_space: crate::space::FocusedSpace,
    target: Option<ResMut<vmux_annotation::ActiveAnnotationSpace>>,
) {
    let Some(mut target) = target else {
        return;
    };
    let Some(active) = focused_space.id() else {
        return;
    };
    if target.0 != active {
        target.0 = active.to_string();
    }
}

fn sync_header_visibility(
    mut headers: Query<(&mut Visibility, &mut Node), With<Header>>,
    added: Query<Entity, (With<Header>, Added<Open>)>,
    mut removed: RemovedComponents<Open>,
) {
    for entity in &added {
        if let Ok((mut visibility, mut node)) = headers.get_mut(entity) {
            *visibility = Visibility::Visible;
            node.display = Display::Flex;
        }
    }

    for entity in removed.read() {
        if let Ok((mut visibility, mut node)) = headers.get_mut(entity) {
            *visibility = Visibility::Hidden;
            node.display = Display::None;
            node.height = Val::Px(0.0);
        }
    }
}

#[vmux_page::page(page = "error")]
pub struct ErrorPage;

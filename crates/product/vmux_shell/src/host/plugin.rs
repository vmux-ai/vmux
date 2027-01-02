use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::overlay::ActiveAnnotationSpace;
use vmux_contract::store::WorkspaceStoredPlugin;
use vmux_contract::{NewTabRequest, WorkspaceKind};
use vmux_ecs::feedback::FeedbackPlugin;
use vmux_ecs::page::PageManifestPlugin;
use vmux_flex::prelude::*;
use vmux_manifest::settings::{SettingsLoadSet, SettingsSectionPlugin};

use super::agent::LayoutAgentPlugin;
use super::bookmark_bridge::BookmarkBridgePlugin;
use super::command::LayoutRequestPlugin;
use super::command_bar_surface::CommandBarSurfacePlugin;
use super::command_bridge::CommandBridgePlugin;
use super::projection::LayoutUiProjectionPlugin;
use super::state_source::LayoutStateSourcePlugin;
use super::store::LayoutStorePlugin;
use crate::active_pane::{ActivatePane, ActivePanePlugin};
use crate::apply::{
    LayoutApplyCancelRequest, LayoutApplyRequest, LayoutApplyResponse, LayoutSnapshotRequest,
    LayoutSnapshotResponse,
};
use crate::archive::ArchivePlugin;
use crate::cef::LayoutCefPlugin;
use crate::host::webview_reveal::WebviewRevealPlugin;
use crate::hosted_page::HostedPagePlugin;
use crate::overlay::LayoutOverlayPlugin;
use crate::page_context::PageContextPlugin;
use crate::pane::{OpenBesideRequest, PanePlugin};
use crate::presentation::PresentationPlugin;
use crate::side_sheet::SideSheetLayoutPlugin;
use crate::space::SpaceLayoutPlugin;
use crate::stack::{CloseStackRequest, StackPlugin};
use crate::tab::TabPlugin;
use crate::toggle::TogglePlugin;
use crate::warm_page::PrewarmPagesPlugin;
use crate::window::WindowLayoutPlugin;
use crate::worktree::{TabDirectoryObserved, WorktreePlugin};
use crate::{
    BrowserGoBackRequest, BrowserGoForwardRequest, BrowserNavigateRequest,
    ContributedCommandChosen, Header, LauncherDismissRequest, LayoutRestoreCommitted,
    LayoutRestoreRequest, LayoutStartupSet, Open, OpenInNewStackRequest, TabLayoutSpawnRequest,
    TerminalLayoutSpawnRequest, apply, settings,
};

#[vmux_page::page]
pub struct LayoutRuntimePlugin;

impl Plugin for LayoutRuntimePlugin {
    fn build(&self, app: &mut App) {
        #[cfg(all(ui, feature = "ui"))]
        {
            app.add_plugins((
                crate::ui::LayoutPage::plugin(),
                crate::ui::ErrorPage::plugin(),
            ));
        }
        app.register_type::<WorkspaceKind>()
            .add_observer(on_header_open_added)
            .add_observer(on_header_open_removed)
            .add_systems(PreUpdate, (sync_annotation_space, sync_overlays))
            .add_message::<LauncherDismissRequest>()
            .add_message::<ActivatePane>()
            .add_message::<BrowserGoBackRequest>()
            .add_message::<BrowserGoForwardRequest>()
            .add_message::<BrowserNavigateRequest>()
            .add_message::<CloseStackRequest>()
            .add_message::<ContributedCommandChosen>()
            .add_message::<LayoutApplyCancelRequest>()
            .add_message::<LayoutApplyRequest>()
            .add_message::<LayoutApplyResponse>()
            .add_message::<LayoutRestoreRequest>()
            .add_message::<LayoutRestoreCommitted>()
            .add_message::<LayoutSnapshotRequest>()
            .add_message::<LayoutSnapshotResponse>()
            .add_message::<NewTabRequest>()
            .add_message::<OpenBesideRequest>()
            .add_message::<OpenInNewStackRequest>()
            .add_message::<TabDirectoryObserved>()
            .add_message::<TabLayoutSpawnRequest>()
            .add_message::<TerminalLayoutSpawnRequest>()
            .add_message::<vmux_ecs::PageOpenRequest>()
            .add_plugins((
                LayoutCefPlugin,
                LayoutRequestPlugin,
                CommandBarSurfacePlugin,
                CommandBridgePlugin,
                LayoutAgentPlugin,
                FeedbackPlugin,
                SettingsSectionPlugin::<settings::LayoutSettings>::default(),
                WorkspaceStoredPlugin::<Open>::default(),
                WorkspaceStoredPlugin::<crate::profile::Profile>::default(),
            ))
            .configure_sets(
                Startup,
                (
                    SettingsLoadSet,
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
                PageManifestPlugin::new(Self::manifest()),
                PageManifestPlugin::new(ErrorPage::manifest()),
                LayoutStorePlugin,
                PageContextPlugin,
                TogglePlugin,
                WebviewRevealPlugin,
                ArchivePlugin,
                PrewarmPagesPlugin,
                HostedPagePlugin,
                BookmarkBridgePlugin,
                vmux_ecs::UiStatePlugin::<crate::state::LayoutUiState>::with_post_update_flush(),
                crate::workspace_snapshot_publish::SnapshotPlugin,
                PresentationPlugin,
            ));
    }
}

fn sync_annotation_space(
    focused_space: crate::space::FocusedSpace,
    mut targets: Populated<&mut ActiveAnnotationSpace>,
) {
    let Some(mut target) = targets.iter_mut().next() else {
        return;
    };
    let Some(active) = focused_space.id() else {
        return;
    };
    if target.0 != active {
        target.0 = active.to_string();
    }
}

fn sync_overlays(
    registered: Query<&vmux_page::RegisteredLayoutOverlay>,
    changed: Query<
        (),
        Or<(
            Added<vmux_page::RegisteredLayoutOverlay>,
            Changed<vmux_page::RegisteredLayoutOverlay>,
        )>,
    >,
    mut removed: RemovedComponents<vmux_page::RegisteredLayoutOverlay>,
    mut layouts: Query<(
        Ref<crate::cef::LayoutCef>,
        &mut vmux_page::LayoutOverlaySlots,
    )>,
) {
    let overlays_changed = !changed.is_empty() || removed.read().next().is_some();
    let any_added_layout = layouts.iter().any(|(layout, _)| layout.is_added());
    if !overlays_changed && !any_added_layout {
        return;
    }
    let mut next: Vec<&'static str> = registered.iter().map(|entry| entry.id).collect();
    next.sort();
    let next = vmux_page::LayoutOverlaySlots(next);
    for (_, mut slots) in &mut layouts {
        if *slots != next {
            *slots = next.clone();
        }
    }
}

fn on_header_open_added(
    trigger: On<Add<Open>>,
    mut headers: Query<(&mut Visibility, &mut Node), With<Header>>,
) {
    if let Ok((mut visibility, mut node)) = headers.get_mut(trigger.event_target()) {
        *visibility = Visibility::Visible;
        node.display = Display::Flex;
    }
}

fn on_header_open_removed(
    trigger: On<Remove<Open>>,
    mut headers: Query<(&mut Visibility, &mut Node), With<Header>>,
) {
    if let Ok((mut visibility, mut node)) = headers.get_mut(trigger.event_target()) {
        *visibility = Visibility::Hidden;
        node.display = Display::None;
        node.height = Val::Px(0.0);
    }
}

#[vmux_page::page(page = "error")]
pub struct ErrorPage;

#[cfg(all(test, feature = "ui"))]
mod tests {
    use super::*;
    use vmux_contract::layout::ERROR_PAGE_URL;

    #[test]
    fn error_page_url_matches_shared_contract() {
        assert_eq!(ErrorPage::url(), ERROR_PAGE_URL);
    }

    #[test]
    fn sync_layout_overlays_tracks_registered_overlays_on_layout_cef() {
        let mut app = App::new();
        app.add_systems(PreUpdate, sync_overlays);
        let registered = app
            .world_mut()
            .spawn(vmux_page::RegisteredLayoutOverlay { id: "annotation" })
            .id();
        let layout = app
            .world_mut()
            .spawn((
                crate::cef::LayoutCef,
                vmux_page::LayoutOverlaySlots::default(),
            ))
            .id();

        app.update();
        let slots = app
            .world()
            .get::<vmux_page::LayoutOverlaySlots>(layout)
            .unwrap();
        assert_eq!(slots.0.len(), 1);
        assert_eq!(slots.0[0], "annotation");

        app.world_mut().despawn(registered);
        app.update();
        let slots = app
            .world()
            .get::<vmux_page::LayoutOverlaySlots>(layout)
            .unwrap();
        assert!(slots.0.is_empty());
    }
}

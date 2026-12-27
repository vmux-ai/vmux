use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::store::WorkspaceStoredPlugin;
use vmux_ecs::UiIpcEventPlugin;
use vmux_flex::prelude::*;

use super::agent::LayoutAgentPlugin;
use super::bookmark_bridge::BookmarkBridgePlugin;
use super::command::LayoutRequestPlugin;
use super::projection::LayoutUiProjectionPlugin;
use super::state_source::LayoutStateSourcePlugin;
use super::store::LayoutStorePlugin;
use crate::active_pane::ActivePanePlugin;
use crate::archive::ArchivePlugin;
use crate::cef::LayoutCefPlugin;
use crate::contract::LayoutContractPlugin;
use crate::event::{
    HeaderAddressFocusRequest, HeaderBackRequest, HeaderForwardRequest,
    HeaderPrivacyMaskToggleRequest, HeaderReloadRequest, HeaderStopRequest, RemoteCopyEvent,
    RemotePairingDismissRequest, RemotePairingShowRequest, RemoteRequest, RemoteRevokeRequest,
    SideSheetProjectOpenRequest, SideSheetProjectPageOpenRequest, SideSheetResizeEvent,
    SideSheetSectionRequest, SideSheetStackActivateRequest, SideSheetStackCloseRequest,
    SideSheetStackCreateRequest,
};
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
        #[cfg(all(ui, feature = "ui"))]
        {
            app.add_plugins((
                crate::ui::LayoutPage::plugin(),
                crate::ui::ErrorPage::plugin(),
            ));
        }
        app.add_observer(on_header_open_added)
            .add_observer(on_header_open_removed)
            .add_systems(PreUpdate, (sync_annotation_space, sync_overlays))
            .add_plugins((
                LayoutContractPlugin,
                LayoutCefPlugin,
                LayoutRequestPlugin,
                LayoutAgentPlugin,
                vmux_ecs::feedback::FeedbackPlugin,
                vmux_feature::settings::SettingsSectionPlugin::<settings::LayoutSettings>::default(
                ),
                UiIpcEventPlugin::<(
                    HeaderBackRequest,
                    HeaderForwardRequest,
                    HeaderReloadRequest,
                    HeaderStopRequest,
                    HeaderAddressFocusRequest,
                    HeaderPrivacyMaskToggleRequest,
                    SideSheetStackActivateRequest,
                    SideSheetStackCloseRequest,
                    SideSheetStackCreateRequest,
                    SideSheetProjectOpenRequest,
                    SideSheetProjectPageOpenRequest,
                )>::default(),
                UiIpcEventPlugin::<(
                    SideSheetSectionRequest,
                    SideSheetResizeEvent,
                    RemoteRequest,
                    RemotePairingShowRequest,
                    RemotePairingDismissRequest,
                    RemoteCopyEvent,
                    RemoteRevokeRequest,
                )>::default(),
            ))
            .add_plugins((
                WorkspaceStoredPlugin::<Open>::default(),
                WorkspaceStoredPlugin::<crate::profile::Profile>::default(),
            ))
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
                vmux_ecs::page::PageManifestPlugin::new(Self::manifest()),
                vmux_ecs::page::PageManifestPlugin::new(ErrorPage::manifest()),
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
    mut targets: Populated<&mut vmux_contract::overlay::ActiveAnnotationSpace>,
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

    #[test]
    fn error_page_url_matches_shared_contract() {
        assert_eq!(ErrorPage::url(), vmux_contract::layout::ERROR_PAGE_URL);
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

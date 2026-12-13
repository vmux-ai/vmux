use bevy_ecs::prelude::*;
use vmux_api::protocol::ProcessId;
use vmux_ecs::{EntityTarget, PageMetadata, PageNavigation};
use vmux_flex::Visibility;

use super::attach::AttachWorld;
use super::navigation::{InlineTransitionSnapshot, PreparingAgentChatView};

impl AttachWorld<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn attach_view(
        &mut self,
        stack: Entity,
        url: &str,
        session_name: &str,
        icon: &vmux_api::PageIcon,
        page_metadata: PageMetadata,
        setup: bool,
        anchor: ProcessId,
        webview: Option<&EntityTarget<vmux_session::host::SessionView>>,
        navigation: Option<&PageNavigation>,
    ) {
        let view = if let Some(webview) = webview {
            vmux_ecs::EntityTargetOps(*webview).entity()
        } else if let Some(navigation) = navigation {
            let previous = self
                .children
                .get(stack)
                .map(|children| children.iter().collect::<Vec<_>>())
                .unwrap_or_default();
            for surface in &previous {
                self.commands
                    .entity(*surface)
                    .try_insert(vmux_layout::hosted_page::SurfaceBlocked);
            }
            let handoff = vmux_layout::hosted_page::SurfaceHandoff::new(
                previous,
                vmux_ecs::PageNavigationOps(*navigation).id(),
                0,
                self.time.elapsed(),
            );
            self.commands
                .spawn((
                    vmux_layout::Browser::hosted_page_with_icon(url, session_name, icon.clone()),
                    handoff,
                    vmux_session::host::SessionView,
                    ChildOf(stack),
                    anchor,
                ))
                .insert(Visibility::Hidden)
                .id()
        } else {
            self.commands
                .spawn((
                    vmux_layout::Browser::hosted_page_with_icon(url, session_name, icon.clone()),
                    vmux_session::host::SessionView,
                    ChildOf(stack),
                    anchor,
                ))
                .id()
        };
        self.commands
            .entity(view)
            .insert((page_metadata, anchor, vmux_session::host::SessionView));
        if setup {
            self.commands
                .entity(view)
                .insert(vmux_session::host::SetupView);
        } else {
            self.commands
                .entity(view)
                .remove::<vmux_session::host::SetupView>();
            self.commands
                .entity(stack)
                .remove::<vmux_session::host::SetupTarget>();
        }
        self.commands.entity(view).remove::<(
            vmux_session::host::SessionManagerView,
            vmux_session::host::SessionCatalogView,
        )>();
        if webview.is_some() {
            self.commands.entity(view).remove::<(
                PreparingAgentChatView,
                InlineTransitionSnapshot,
                vmux_start::StartInlineTransitionView,
                vmux_ecs::launcher::HostsLauncher,
                vmux_ecs::page::PageReady,
            )>();
        }
    }
}

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_time::prelude::*;
use vmux_api::PageIcon;
use vmux_api::protocol::ProcessId;
use vmux_contract::PageNavigation;
use vmux_contract::launcher::{HostsLauncher, StartInlineTransitionView};
use vmux_contract::layout::surface::{HostedPageBundle, SurfaceBlocked, SurfaceHandoff};
use vmux_contract::session::surface::{
    SessionCatalogView, SessionManagerView, SessionView, SetupTarget, SetupView,
};
use vmux_ecs::page::PageReady;
use vmux_ecs::{EntityTarget, EntityTargetOps, PageMetadata};
use vmux_flex::Visibility;

use super::navigation::{InlineTransitionSnapshot, PreparingAgentChatView};

#[derive(SystemParam)]
pub(super) struct AttachView<'w, 's> {
    pub(super) children: Query<'w, 's, &'static Children>,
    time: Res<'w, Time>,
    pub(super) commands: Commands<'w, 's>,
}

impl AttachView<'_, '_> {
    pub(super) fn attach(
        &mut self,
        stack: Entity,
        (url, session_name, icon, page_metadata): (&str, &str, &PageIcon, PageMetadata),
        (setup, anchor): (bool, ProcessId),
        (webview, navigation): (Option<&EntityTarget<SessionView>>, Option<&PageNavigation>),
    ) {
        let view = if let Some(webview) = webview {
            EntityTargetOps(*webview).entity()
        } else if let Some(navigation) = navigation {
            let previous = self
                .children
                .get(stack)
                .map(|children| children.iter().collect::<Vec<_>>())
                .unwrap_or_default();
            for surface in &previous {
                self.commands.entity(*surface).try_insert(SurfaceBlocked);
            }
            let handoff = SurfaceHandoff::from((previous, navigation.0, 0, self.time.elapsed()));
            let mut bundle = HostedPageBundle::from((url, session_name, icon.clone()));
            bundle.visibility = Visibility::Hidden;
            self.commands
                .spawn((bundle, handoff, SessionView, ChildOf(stack), anchor))
                .id()
        } else {
            self.commands
                .spawn((
                    HostedPageBundle::from((url, session_name, icon.clone())),
                    SessionView,
                    ChildOf(stack),
                    anchor,
                ))
                .id()
        };
        let mut entity = self.commands.entity(view);
        entity.insert((page_metadata, anchor, SessionView));
        if setup {
            entity.insert(SetupView);
        } else {
            entity.remove::<SetupView>();
            self.commands.entity(stack).remove::<SetupTarget>();
        }
        self.commands
            .entity(view)
            .remove::<(SessionManagerView, SessionCatalogView)>();
        if webview.is_some() {
            self.commands.entity(view).remove::<(
                PreparingAgentChatView,
                InlineTransitionSnapshot,
                StartInlineTransitionView,
                HostsLauncher,
                PageReady,
            )>();
        }
    }
}

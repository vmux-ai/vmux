use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_time::prelude::*;
use vmux_api::protocol::ProcessId;
use vmux_contract::PageNavigation;
use vmux_ecs::{EntityTarget, PageMetadata};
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
        (url, session_name, icon, page_metadata): (&str, &str, &vmux_api::PageIcon, PageMetadata),
        (setup, anchor): (bool, ProcessId),
        (webview, navigation): (
            Option<&EntityTarget<vmux_contract::session::surface::SessionView>>,
            Option<&PageNavigation>,
        ),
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
                    .try_insert(vmux_contract::layout::surface::SurfaceBlocked);
            }
            let handoff = vmux_contract::layout::surface::SurfaceHandoff::from((
                previous,
                navigation.0,
                0,
                self.time.elapsed(),
            ));
            let mut bundle = vmux_contract::layout::surface::HostedPageBundle::from((
                url,
                session_name,
                icon.clone(),
            ));
            bundle.visibility = Visibility::Hidden;
            self.commands
                .spawn((
                    bundle,
                    handoff,
                    vmux_contract::session::surface::SessionView,
                    ChildOf(stack),
                    anchor,
                ))
                .id()
        } else {
            self.commands
                .spawn((
                    vmux_contract::layout::surface::HostedPageBundle::from((
                        url,
                        session_name,
                        icon.clone(),
                    )),
                    vmux_contract::session::surface::SessionView,
                    ChildOf(stack),
                    anchor,
                ))
                .id()
        };
        let mut entity = self.commands.entity(view);
        entity.insert((
            page_metadata,
            anchor,
            vmux_contract::session::surface::SessionView,
        ));
        if setup {
            entity.insert(vmux_contract::session::surface::SetupView);
        } else {
            entity.remove::<vmux_contract::session::surface::SetupView>();
            self.commands
                .entity(stack)
                .remove::<vmux_contract::session::surface::SetupTarget>();
        }
        self.commands.entity(view).remove::<(
            vmux_contract::session::surface::SessionManagerView,
            vmux_contract::session::surface::SessionCatalogView,
        )>();
        if webview.is_some() {
            self.commands.entity(view).remove::<(
                PreparingAgentChatView,
                InlineTransitionSnapshot,
                vmux_contract::launcher::StartInlineTransitionView,
                vmux_contract::launcher::HostsLauncher,
                vmux_ecs::page::PageReady,
            )>();
        }
    }
}

use bevy_ecs::prelude::*;
use vmux_api::PageIcon;
use vmux_ecs::{EntityTarget, PageMetadata, PageOpenTask};
use vmux_flex::Visibility;
use vmux_session::host::{SessionManagerView, SessionView, SetupTarget, SetupView};
use vmux_session::{Route, Session};

use super::PageOpener;

impl PageOpener<'_, '_> {
    pub(super) fn open_session_view(
        &mut self,
        task: &PageOpenTask,
        session: Entity,
        name: &str,
        agent_id: &str,
        anchor: vmux_ecs::ProcessId,
        transition_webview: Option<Entity>,
    ) {
        let stack = task.stack;
        self.retarget_handoff(transition_webview, task.id);
        let setup = Route::parse(&task.url) == Some(Route::Setup);
        let title = if setup {
            let config = self
                .settings
                .agent
                .acp
                .iter()
                .find(|config| config.id == agent_id);
            let agent = self.catalog.profile_name(agent_id, config);
            vmux_ui::i18n::translate_with(
                "onboarding-setup-agent",
                &[("agent", vmux_ui::i18n::TranslationValue::String(&agent))],
            )
        } else {
            name.to_string()
        };
        let url = if setup {
            Route::Setup.url()
        } else {
            self.sessions
                .get(session)
                .map(|(_, id, ..)| Route::Session(id.clone()).url())
                .unwrap_or_else(|_| Route::Manager.url())
        };
        let view = transition_webview.unwrap_or_else(|| {
            let previous = self.previous_surfaces(stack, None);
            for surface in &previous {
                self.commands
                    .entity(*surface)
                    .try_insert(vmux_layout::hosted_page::SurfaceBlocked);
            }
            self.commands
                .spawn((
                    vmux_layout::Browser::hosted_page(&url, name),
                    self.new_handoff(previous, task.id),
                    SessionView,
                    ChildOf(stack),
                    anchor,
                ))
                .insert(Visibility::Hidden)
                .id()
        });
        self.commands.entity(view).insert((
            PageMetadata {
                url,
                title,
                bg_color: None,
                icon: self
                    .catalog
                    .icon(agent_id)
                    .map(PageIcon::favicon)
                    .unwrap_or_default(),
            },
            SessionView,
            anchor,
        ));
        self.commands.entity(view).remove::<SessionManagerView>();
        if setup {
            self.commands.entity(view).insert(SetupView);
        } else {
            self.commands.entity(view).remove::<SetupView>();
            self.commands.entity(stack).remove::<SetupTarget>();
        }
        self.commands
            .entity(stack)
            .insert(EntityTarget::<Session>::new(session));
    }

    pub(super) fn retarget_handoff(
        &mut self,
        webview: Option<Entity>,
        navigation: vmux_ecs::PageOpenId,
    ) {
        let Some(webview) = webview else {
            return;
        };
        if let Ok(mut handoff) = self.handoffs.get_mut(webview) {
            vmux_layout::hosted_page::SurfaceHandoffMut(&mut handoff)
                .retarget_navigation(navigation, self.time.elapsed());
        }
    }
}

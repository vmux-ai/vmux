use bevy::prelude::*;
use vmux_ecs::{PageMetadata, PageOpenTask};
use vmux_flex::Visibility;
use vmux_session::host::{SessionManagerView, SessionView, SetupView};
use vmux_ui::i18n::translate;

use super::PageOpener;

impl PageOpener<'_, '_> {
    pub(super) fn open_manager(
        &mut self,
        task_entity: Entity,
        task: &PageOpenTask,
        transition_webview: Option<Entity>,
        url: &str,
    ) {
        let title = translate("sessions-title");
        let view = self.open_surface(task_entity, task, transition_webview, url, &title);
        self.commands.entity(view).insert(SessionManagerView);
    }

    pub(super) fn open_surface(
        &mut self,
        task_entity: Entity,
        task: &PageOpenTask,
        transition_webview: Option<Entity>,
        url: &str,
        title: &str,
    ) -> Entity {
        let stack = task.stack;
        self.retarget_handoff(transition_webview, task.id);
        let view = transition_webview.unwrap_or_else(|| {
            let previous = self.previous_surfaces(stack, None);
            for surface in &previous {
                self.commands
                    .entity(*surface)
                    .try_insert(vmux_layout::hosted_page::SurfaceBlocked);
            }
            let handoff = self.new_handoff(previous, task.id);
            if let Some(view) = self.renderer_pool.take(url, task_entity) {
                self.commands
                    .entity(view)
                    .insert((handoff, ChildOf(stack), Visibility::Hidden));
                return view;
            }
            self.commands
                .spawn((
                    vmux_layout::Browser::hosted_page(url, title),
                    handoff,
                    ChildOf(stack),
                ))
                .insert(Visibility::Hidden)
                .id()
        });
        self.commands
            .entity(view)
            .remove::<(SessionView, SessionManagerView, SetupView)>()
            .insert(PageMetadata {
                url: url.to_string(),
                title: title.to_string(),
                bg_color: None,
                icon: default(),
            });
        view
    }

    pub(super) fn open_provider(
        &mut self,
        task: &PageOpenTask,
        transition_webview: Option<Entity>,
    ) {
        let title = translate("sessions-title");
        self.retarget_handoff(transition_webview, task.id);
        let view = transition_webview.unwrap_or_else(|| {
            let previous = self.previous_surfaces(task.stack, None);
            for surface in &previous {
                self.commands
                    .entity(*surface)
                    .try_insert(vmux_layout::hosted_page::SurfaceBlocked);
            }
            self.commands
                .spawn((
                    vmux_layout::Browser::hosted_page(&task.url, &title),
                    self.new_handoff(previous, task.id),
                    SessionView,
                    ChildOf(task.stack),
                ))
                .insert(Visibility::Hidden)
                .id()
        });
        self.commands
            .entity(view)
            .remove::<SessionManagerView>()
            .insert((
                PageMetadata {
                    url: task.url.clone(),
                    title,
                    bg_color: None,
                    icon: default(),
                },
                SessionView,
            ));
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
            handoff.retarget(navigation, self.time.elapsed());
        }
    }
}

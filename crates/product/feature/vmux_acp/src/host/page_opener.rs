use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_time::prelude::*;
use vmux_api::PageIcon;
use vmux_contract::PageOpenTask;
use vmux_contract::layout::surface::{
    HostedPageBundle, RendererPool, SurfaceBlocked, SurfaceHandoff,
};
use vmux_contract::session::Session;
use vmux_contract::session::surface::{SessionManagerView, SessionView, SetupTarget, SetupView};
use vmux_ecs::{EntityTarget, PageMetadata};
use vmux_flex::Visibility;

pub(super) use self::catalog::AcpCatalog;
pub(super) use self::session::SessionOpener;
pub(super) use self::workspace::AgentPageOpenWorkspace;

mod catalog;
mod session;
mod workspace;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct RetryRequested;

#[derive(SystemParam)]
pub(in crate::host) struct PageSurfaceOpener<'w, 's> {
    children: Query<'w, 's, &'static Children>,
    handoffs: Query<'w, 's, &'static mut SurfaceHandoff>,
    renderer_pool: RendererPool<'w, 's>,
    time: Res<'w, Time>,
    setup_views: Query<'w, 's, (), With<SetupView>>,
}

impl PageSurfaceOpener<'_, '_> {
    pub(in crate::host) fn setup_view(&self, stack: Entity) -> Option<Entity> {
        self.children
            .get(stack)
            .ok()?
            .iter()
            .find(|child| self.setup_views.contains(*child))
    }

    pub(super) fn new_handoff(
        &self,
        previous: Vec<Entity>,
        nav: vmux_ecs::PageOpenId,
    ) -> SurfaceHandoff {
        SurfaceHandoff::from((previous, nav, 0, self.time.elapsed()))
    }

    pub(in crate::host) fn acquire(
        &mut self,
        task: &PageOpenTask,
        transition_webview: Option<Entity>,
        url: &str,
        title: &str,
        pool_task: Option<Entity>,
        commands: &mut Commands,
    ) -> Entity {
        if let Some(webview) = transition_webview {
            let handoff = self.new_handoff(Vec::new(), task.id);
            if let Ok(mut existing) = self.handoffs.get_mut(webview) {
                existing.navigation = handoff.navigation;
                existing.navigation_started = false;
                existing.started_at = handoff.started_at;
            }
            return webview;
        }
        let previous: Vec<Entity> = self
            .children
            .get(task.stack)
            .map(|children| children.iter().collect())
            .unwrap_or_default();
        for surface in &previous {
            commands.entity(*surface).try_insert(SurfaceBlocked);
        }
        let handoff = self.new_handoff(previous, task.id);
        if let Some(task_entity) = pool_task
            && let Some(view) = self.renderer_pool.take(url, task_entity)
        {
            commands
                .entity(view)
                .insert((handoff, ChildOf(task.stack), Visibility::Hidden));
            return view;
        }
        commands
            .spawn((
                HostedPageBundle::from((url, title)),
                handoff,
                ChildOf(task.stack),
            ))
            .insert(Visibility::Hidden)
            .id()
    }

    pub(in crate::host) fn open_session_view(
        &mut self,
        task: &PageOpenTask,
        (session, anchor, setup): (Entity, vmux_ecs::ProcessId, bool),
        (url, title, icon): (String, String, PageIcon),
        transition_webview: Option<Entity>,
        commands: &mut Commands,
    ) {
        let view = self.acquire(task, transition_webview, &url, &title, None, commands);
        let metadata = PageMetadata {
            url,
            title,
            bg_color: None,
            icon,
        };
        let mut entity = commands.entity(view);
        entity
            .insert((metadata, SessionView, anchor))
            .remove::<SessionManagerView>();
        if setup {
            entity.insert(SetupView);
        } else {
            entity.remove::<SetupView>();
            commands.entity(task.stack).remove::<SetupTarget>();
        }
        commands
            .entity(task.stack)
            .insert(EntityTarget::<Session>::new(session));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy_ecs::system::RunSystemOnce;

    use super::*;

    #[test]
    fn cold_session_handoff_times_out_if_the_page_never_paints() {
        let mut world = World::new();
        world.insert_resource(Time::<()>::default());
        let navigation = vmux_ecs::PageOpenId::new();

        let handoff = world
            .run_system_once(move |surfaces: PageSurfaceOpener| {
                surfaces.new_handoff(Vec::new(), navigation)
            })
            .unwrap();

        let now = world.resource::<Time>().elapsed();
        assert!(
            now + Duration::from_secs(10)
                >= handoff.started_at.saturating_add(SurfaceHandoff::TIMEOUT)
        );
    }
}

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_time::prelude::*;
use vmux_api::PageIcon;
use vmux_contract::layout::surface::{
    HostedPageBundle, RendererPool, SurfaceBlocked, SurfaceHandoff,
};
use vmux_contract::session::surface::{SessionManagerView, SessionView, SetupTarget, SetupView};
use vmux_contract::session::{Route, Session};
use vmux_ecs::{EntityTarget, PageMetadata, PageOpenId, ProcessId};
use vmux_flex::Visibility;

pub(super) struct SurfacePlugin;

impl Plugin for SurfacePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(acquire_static)
            .add_observer(acquire_session);
    }
}

#[derive(Event)]
pub(super) struct AcquireStaticSurface {
    pub(super) stack: Entity,
    pub(super) navigation: PageOpenId,
    pub(super) transition_webview: Option<Entity>,
    pub(super) url: String,
    pub(super) title: String,
    pub(super) pool_task: Option<Entity>,
    pub(super) route: Route,
}

#[derive(Event)]
pub(super) struct AcquireSessionSurface {
    pub(super) stack: Entity,
    pub(super) navigation: PageOpenId,
    pub(super) transition_webview: Option<Entity>,
    pub(super) url: String,
    pub(super) title: String,
    pub(super) icon: PageIcon,
    pub(super) session: Entity,
    pub(super) anchor: ProcessId,
    pub(super) setup: bool,
}

fn acquire_static(
    trigger: On<AcquireStaticSurface>,
    children: Query<&Children>,
    mut handoffs: Query<&mut SurfaceHandoff>,
    mut renderer_pool: RendererPool,
    time: Res<Time>,
    mut commands: Commands,
) {
    let request = trigger.event();
    let now = Time::elapsed(&time);
    let view = if let Some(webview) = request.transition_webview {
        let handoff = SurfaceHandoff::from((Vec::new(), request.navigation, 0, now));
        if let Ok(mut existing) = handoffs.get_mut(webview) {
            existing.navigation = handoff.navigation;
            existing.navigation_started = false;
            existing.started_at = handoff.started_at;
        }
        webview
    } else {
        let previous: Vec<Entity> = children
            .get(request.stack)
            .map(|items| items.iter().collect())
            .unwrap_or_default();
        for surface in &previous {
            commands.entity(*surface).try_insert(SurfaceBlocked);
        }
        let handoff = SurfaceHandoff::from((previous, request.navigation, 0, now));
        if let Some(task_entity) = request.pool_task
            && let Some(view) = renderer_pool.take(&request.url, task_entity)
        {
            commands
                .entity(view)
                .insert((handoff, ChildOf(request.stack), Visibility::Hidden));
            view
        } else {
            commands
                .spawn((
                    HostedPageBundle::from((request.url.as_str(), request.title.as_str())),
                    handoff,
                    ChildOf(request.stack),
                ))
                .insert(Visibility::Hidden)
                .id()
        }
    };
    let metadata = PageMetadata {
        url: request.url.clone(),
        title: request.title.clone(),
        bg_color: None,
        icon: Default::default(),
    };
    let mut target = commands.entity(view);
    match request.route {
        Route::Manager => {
            target
                .remove::<(SessionView, SetupView)>()
                .insert((metadata, SessionManagerView));
        }
        Route::Provider { .. } => {
            target
                .remove::<SessionManagerView>()
                .insert((metadata, SessionView));
        }
        Route::Setup => {
            target
                .remove::<(SessionView, SessionManagerView)>()
                .insert((metadata, SetupView));
        }
        Route::Session(_) => {}
    }
}

fn acquire_session(
    trigger: On<AcquireSessionSurface>,
    children: Query<&Children>,
    mut handoffs: Query<&mut SurfaceHandoff>,
    time: Res<Time>,
    setup_views: Query<(), With<SetupView>>,
    mut commands: Commands,
) {
    let request = trigger.event();
    let now = Time::elapsed(&time);
    let transition_webview = if request.setup {
        request.transition_webview.or_else(|| {
            children
                .get(request.stack)
                .ok()?
                .iter()
                .find(|child| setup_views.contains(*child))
        })
    } else {
        request.transition_webview
    };
    let view = if let Some(webview) = transition_webview {
        let handoff = SurfaceHandoff::from((Vec::new(), request.navigation, 0, now));
        if let Ok(mut existing) = handoffs.get_mut(webview) {
            existing.navigation = handoff.navigation;
            existing.navigation_started = false;
            existing.started_at = handoff.started_at;
        }
        webview
    } else {
        let previous: Vec<Entity> = children
            .get(request.stack)
            .map(|items| items.iter().collect())
            .unwrap_or_default();
        for surface in &previous {
            commands.entity(*surface).try_insert(SurfaceBlocked);
        }
        let handoff = SurfaceHandoff::from((previous, request.navigation, 0, now));
        commands
            .spawn((
                HostedPageBundle::from((request.url.as_str(), request.title.as_str())),
                handoff,
                ChildOf(request.stack),
            ))
            .insert(Visibility::Hidden)
            .id()
    };
    let metadata = PageMetadata {
        url: request.url.clone(),
        title: request.title.clone(),
        bg_color: None,
        icon: request.icon.clone(),
    };
    let mut target = commands.entity(view);
    target
        .insert((metadata, SessionView, request.anchor))
        .remove::<SessionManagerView>();
    if request.setup {
        target.insert(SetupView);
    } else {
        target.remove::<SetupView>();
        commands.entity(request.stack).remove::<SetupTarget>();
    }
    commands
        .entity(request.stack)
        .insert(EntityTarget::<Session>::new(request.session));
}

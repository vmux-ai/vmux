use std::marker::PhantomData;
use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy_cef::prelude::BinIpcBlocked;
use vmux_ecs::page::{HostedPage, HostsPage, PageManifest};
use vmux_ecs::{PageMetadata, PageNavigation, PageOpenId, PageOpenSet, PageTransition};

use crate::cef::Browser;
use crate::page_slot::{Current, CurrentOps, Transition, TransitionOps};

pub use routing::HostedPagePlugin;

mod handoff;
mod routing;
#[cfg(test)]
mod tests;

pub struct HostedUiPlugin<M: Component + Default> {
    manifest: PageManifest,
    marker: PhantomData<fn() -> M>,
}

impl<M: Component + Default> HostedUiPlugin<M> {
    pub const fn new(manifest: PageManifest) -> Self {
        Self {
            manifest,
            marker: PhantomData,
        }
    }
}

impl<M: Component + Default> Plugin for HostedUiPlugin<M> {
    fn build(&self, app: &mut App) {
        let hosted = if self.manifest.owns_subtree {
            HostedPage::subtree(self.manifest.url, self.manifest.title)
        } else {
            HostedPage::page(self.manifest.url, self.manifest.title)
        };
        app.insert_resource(HostedUiManifest::<M>::new(self.manifest))
            .add_plugins(
                vmux_ecs::page::PageManifestOps(&self.manifest)
                    .plugin()
                    .hosted(hosted),
            )
            .add_systems(
                Update,
                sync_hosted_view::<M>.after(PageOpenSet::HandleKnownPages),
            );
    }
}

#[derive(Resource)]
struct HostedUiManifest<M> {
    page: PageManifest,
    marker: PhantomData<fn() -> M>,
}

impl<M> HostedUiManifest<M> {
    const fn new(page: PageManifest) -> Self {
        Self {
            page,
            marker: PhantomData,
        }
    }
}

fn sync_hosted_view<M: Component + Default>(
    manifest: Res<HostedUiManifest<M>>,
    views: Query<(Entity, &PageMetadata, Has<M>), (With<HostsPage>, Changed<PageMetadata>)>,
    mut commands: Commands,
) {
    for (entity, page, marked) in &views {
        match (
            vmux_ecs::page::PageManifestOps(&manifest.page).answers_for(&page.url),
            marked,
        ) {
            (true, false) => {
                commands.entity(entity).try_insert(M::default());
            }
            (false, true) => {
                commands.entity(entity).remove::<M>();
            }
            _ => {}
        }
    }
}

#[derive(EntityEvent)]
pub struct SurfaceCancelRequest {
    #[event_target]
    pub webview: Entity,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HandoffCommitSet;

#[derive(Component)]
pub(crate) struct Surface(String);

impl Surface {
    pub(crate) fn new(url: &str) -> Self {
        Self(url.to_string())
    }
}

#[derive(Component)]
#[require(PageTransition)]
pub struct SurfaceHandoff {
    previous: Vec<Entity>,
    navigation: PageOpenId,
    baseline_navigation_revision: u64,
    navigation_started: bool,
    retain_visible: bool,
    fallback: Option<PageMetadata>,
    started_at: Duration,
    rollback: bool,
    error_fallback: bool,
}

impl SurfaceHandoff {
    pub fn new(
        previous: Vec<Entity>,
        navigation: PageOpenId,
        baseline_navigation_revision: u64,
        now: Duration,
    ) -> Self {
        Self {
            previous,
            navigation,
            baseline_navigation_revision,
            navigation_started: false,
            retain_visible: false,
            fallback: None,
            started_at: now,
            rollback: false,
            error_fallback: false,
        }
    }

    pub(crate) fn retaining(previous: Vec<Entity>, navigation: PageOpenId, now: Duration) -> Self {
        Self {
            previous,
            navigation,
            baseline_navigation_revision: 0,
            navigation_started: false,
            retain_visible: true,
            fallback: None,
            started_at: now,
            rollback: false,
            error_fallback: false,
        }
    }

    fn rollback(previous: Vec<Entity>, navigation: PageOpenId, now: Duration) -> Self {
        Self {
            previous,
            navigation,
            baseline_navigation_revision: 0,
            navigation_started: false,
            retain_visible: true,
            fallback: None,
            started_at: now,
            rollback: true,
            error_fallback: false,
        }
    }

    pub fn with_fallback(mut self, fallback: Option<PageMetadata>) -> Self {
        self.fallback = fallback;
        self
    }

    fn with_error_fallback(mut self) -> Self {
        self.error_fallback = true;
        self
    }
}

#[derive(Clone, Copy)]
pub struct SurfaceHandoffOps<'a>(pub &'a SurfaceHandoff);

impl<'a> SurfaceHandoffOps<'a> {
    pub fn baseline_navigation_revision(self) -> u64 {
        self.0.baseline_navigation_revision
    }

    pub fn navigation_started(self) -> bool {
        self.0.navigation_started
    }

    pub fn retain_visible(self) -> bool {
        self.0.retain_visible
    }

    pub fn requires_paint(self, paint_ready: bool) -> bool {
        !paint_ready && !self.0.retain_visible
    }

    pub fn previous(self) -> &'a [Entity] {
        &self.0.previous
    }

    pub fn navigation(self) -> PageOpenId {
        self.0.navigation
    }

    pub fn fallback(self) -> Option<&'a PageMetadata> {
        self.0.fallback.as_ref()
    }

    pub fn timed_out(self, now: Duration) -> bool {
        now >= self.deadline()
    }

    pub fn deadline(self) -> Duration {
        self.0.started_at.saturating_add(Duration::from_secs(10))
    }

    pub fn can_finish(self, navigation: &PageNavigation, painted_after: bool) -> bool {
        self.0.navigation_started && self.matches(navigation) && painted_after
    }

    pub fn matches(self, navigation: &PageNavigation) -> bool {
        vmux_ecs::PageNavigationOps(*navigation).matches(self.0.navigation)
    }
}

pub struct SurfaceHandoffMut<'a>(pub &'a mut SurfaceHandoff);

impl SurfaceHandoffMut<'_> {
    pub fn defer(&mut self, now: Duration) {
        if !self.0.navigation_started {
            self.0.started_at = now;
        }
    }

    pub fn begin_navigation(&mut self, baseline_navigation_revision: u64, now: Duration) {
        self.0.baseline_navigation_revision = baseline_navigation_revision;
        self.0.navigation_started = true;
        self.0.started_at = now;
    }

    pub fn retarget_navigation(&mut self, navigation: PageOpenId, now: Duration) {
        self.0.navigation = navigation;
        self.0.navigation_started = false;
        self.0.started_at = now;
    }

    pub(crate) fn retarget(
        &mut self,
        previous: Vec<Entity>,
        navigation: PageOpenId,
        now: Duration,
    ) {
        for surface in previous {
            if !self.0.previous.contains(&surface) {
                self.0.previous.push(surface);
            }
        }
        self.retarget_navigation(navigation, now);
    }
}

#[derive(Component)]
pub struct SurfacePaintReady;

#[derive(Component)]
pub struct SurfacePresentationReady;

#[derive(Component)]
pub struct SurfaceTransitionReady;

#[derive(Component)]
pub struct SurfaceHandoffFailed;

#[derive(Component)]
#[require(BinIpcBlocked)]
pub struct SurfaceBlocked;

#[derive(Component)]
pub struct SurfaceInteractionRestore;

#[derive(Component)]
pub(crate) struct RetiredSurface;

#[derive(SystemParam)]
pub struct StackSurface<'w, 's> {
    children: Query<'w, 's, &'static Children>,
    surfaces: Query<'w, 's, (), With<Browser>>,
    handoffs: Query<'w, 's, &'static SurfaceHandoff>,
    navigations: Query<'w, 's, &'static PageNavigation>,
    currents: Query<'w, 's, &'static Current>,
    transitions: Query<'w, 's, &'static Transition>,
}

impl StackSurface<'_, '_> {
    pub fn current(&self, stack: Entity) -> Option<Entity> {
        let current = CurrentOps(self.currents.get(stack).ok()?).surface()?;
        self.surfaces.contains(current).then_some(current)
    }

    pub fn incoming(&self, stack: Entity) -> Option<Entity> {
        let request = vmux_ecs::PageNavigationOps(*self.navigations.get(stack).ok()?).id();
        self.incoming_for(stack, request)
    }

    pub fn incoming_for(&self, stack: Entity, request: PageOpenId) -> Option<Entity> {
        if let Ok(transition) = self.transitions.get(stack) {
            let incoming = TransitionOps(transition).incoming();
            if TransitionOps(transition).request() == request && self.surfaces.contains(incoming) {
                return Some(incoming);
            }
        }
        let children = self.children.get(stack).ok()?;
        children.iter().find(|child| {
            self.surfaces.contains(*child)
                && self
                    .handoffs
                    .get(*child)
                    .is_ok_and(|handoff| SurfaceHandoffOps(handoff).navigation() == request)
        })
    }

    pub fn is_current(&self, stack: Entity, surface: Entity) -> bool {
        self.current(stack) == Some(surface)
    }

    pub fn is_settled(&self, stack: Entity, surface: Entity) -> bool {
        self.currents.get(stack).is_ok_and(|current| {
            !self.transitions.contains(stack) && CurrentOps(current).surface() == Some(surface)
        }) || !self.handoffs.contains(surface) && self.is_current(stack, surface)
    }
}

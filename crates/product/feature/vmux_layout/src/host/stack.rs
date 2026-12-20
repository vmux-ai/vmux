use bevy::ecs::system::{Commands, SystemParam};
use bevy::prelude::*;
use bevy::window::{ClosingWindow, PrimaryWindow};
use moonshine_save::prelude::*;
use vmux_ecs::page::{PageMetadataCatalog, PagePlacementCatalog};
use vmux_ecs::store::StoreAppExt;
pub use vmux_ecs::workspace::{ComputeFocusSet, StackCommandSet};
use vmux_ecs::{PageMetadata, PageOpenRequest, PageOpenTarget};
#[cfg(test)]
use vmux_feature::manifest::FeaturePlugin;
use vmux_flex::prelude::*;
use vmux_history::LastActivatedAt;

pub use crate::active_pane::FocusedStack;
use crate::presentation::{Projection, Retiring, Transition};

use super::command::LayoutRequestSet;
use close::ClosePlugin;
use focus::FocusPlugin;
pub use focus::{ActiveTabParam, LayoutFocus};
use request::OpenCommandRequest;
pub use request::{
    CloseRequest, CloseStackReason, CloseStackRequest, FocusRequest, MoveRequest, OpenPolicy,
    OpenRequest,
};

mod close;
mod focus;
mod request;
#[cfg(test)]
mod tests;

pub struct StackPlugin;

impl Plugin for StackPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<vmux_ecs::PrimitivesPlugin>() {
            app.add_plugins(vmux_ecs::PrimitivesPlugin);
        }
        #[cfg(test)]
        app.add_plugins(FeaturePlugin::<crate::Feature>::default());
        if !app.is_plugin_added::<vmux_command::CommandRuntimePlugin>() {
            app.add_plugins(vmux_command::CommandRuntimePlugin);
        }
        app.add_message::<OpenRequest>()
            .add_message::<OpenCommandRequest>()
            .add_message::<PageOpenRequest>()
            .register_stored::<Stack>()
            .configure_sets(
                Update,
                (OpenPhase, ClosePhase, FocusPhase, ShiftPhase)
                    .chain()
                    .in_set(StackCommandSet)
                    .in_set(LayoutRequestSet::Handle),
            )
            .configure_sets(
                Update,
                CloseStackSet
                    .after(ClosePhase)
                    .in_set(LayoutRequestSet::Handle),
            )
            .add_plugins((ClosePlugin, FocusPlugin))
            .add_systems(
                Startup,
                open_startup_url_if_no_stacks
                    .in_set(crate::LayoutStartupSet::Post)
                    .in_set(OpenStartupPageSet),
            )
            .add_systems(
                Update,
                (forward_open_command, open).chain().in_set(OpenPhase),
            )
            .add_systems(
                Update,
                bevy::ecs::schedule::ApplyDeferred
                    .after(LayoutRequestSet::Handle)
                    .before(ComputeFocusSet),
            )
            .add_systems(
                Update,
                open_startup_url_if_no_stacks
                    .in_set(OpenStartupPageSet)
                    .after(crate::window::WindowShellSet)
                    .after(crate::window::TabLayoutSpawnSet)
                    .after(LayoutRequestSet::Handle)
                    .before(crate::active::ActiveSystemSet::Descendants)
                    .before(ComputeFocusSet)
                    .before(vmux_ecs::PageOpenSet::ResolveTarget),
            );
    }
}

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct CloseStackSet;

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct OpenStartupPageSet;

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct OpenPhase;

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct ClosePhase;

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct FocusPhase;

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct ShiftPhase;

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
#[type_path = "vmux_desktop::layout::stack"]
#[require(
    Save,
    LastActivatedAt,
    crate::presentation::Layer,
    crate::page_slot::Current
)]
pub struct Stack {
    pub scroll_x: f32,
    pub scroll_y: f32,
}

impl Stack {
    pub fn bundle() -> impl Bundle {
        (
            Self::default(),
            crate::page_slot::Current::default(),
            PageMetadata::default(),
            Transform::default(),
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                ..default()
            },
        )
    }
}

fn forward_open_command(
    mut commands: MessageReader<OpenCommandRequest>,
    mut opens: MessageWriter<OpenRequest>,
) {
    for request in commands.read() {
        opens.write(OpenRequest {
            url: request.url.clone(),
            policy: OpenPolicy::ReplaceStartup,
        });
    }
}

fn open(
    mut reader: MessageReader<OpenRequest>,
    active_tab_param: ActiveTabParam,
    focus: LayoutFocus,
    focused_space: crate::space::FocusedSpace,
    target: StackOpenTarget,
    metadata: PageMetadataCatalog,
    mut page_open_requests: MessageWriter<PageOpenRequest>,
    mut commands: Commands,
) {
    let mut startup_reused = false;
    let mut pending = Vec::<(String, Entity)>::new();
    for request in reader.read() {
        let (active_tab, active_pane, active_stack) = focus.resolve(active_tab_param.get());
        let Some(pane) = active_pane else {
            continue;
        };
        let startup_url = focused_space.resolved_startup_url();
        let url = request
            .url
            .clone()
            .filter(|url| !url.is_empty())
            .unwrap_or_else(|| startup_url.clone());
        let reusable = active_tab.and_then(|tab| match request.policy {
            OpenPolicy::FocusExact => target
                .exact(&focus, tab, &url)
                .or_else(|| target.pending_exact(&pending, &url)),
            OpenPolicy::FocusReusable => target
                .reusable(&focus, tab, &url)
                .or_else(|| target.pending_reusable(&pending, &url)),
            OpenPolicy::NewStack | OpenPolicy::ReplaceStartup => None,
        });
        if let Some(stack) = reusable {
            target.retain_current_until_presented(&focus, stack, &mut commands);
            focus.focus_stack(stack, &mut commands);
            if target.navigates(stack, &url) {
                page_open_requests.write(PageOpenRequest {
                    target: PageOpenTarget::Stack(stack),
                    url: url.clone(),
                    request_id: None,
                });
            }
            continue;
        }
        let stack = active_stack.filter(|stack| {
            if request.policy != OpenPolicy::ReplaceStartup
                || startup_reused
                || !target.is_startup(*stack, &startup_url)
            {
                return false;
            }
            startup_reused = true;
            true
        });
        let stack = stack.unwrap_or_else(|| {
            let stack = commands
                .spawn((Stack::bundle(), LastActivatedAt::now(), ChildOf(pane)))
                .id();
            if let Some(previous) = active_stack.map(|stack| target.reveal_previous(stack)) {
                commands.entity(stack).insert(Transition::retain(previous));
            }
            stack
        });
        commands
            .entity(stack)
            .insert(metadata.metadata_for(&url, &url));
        page_open_requests.write(PageOpenRequest {
            target: PageOpenTarget::Stack(stack),
            url: url.clone(),
            request_id: None,
        });
        pending.push((url, stack));
    }
}

#[derive(SystemParam)]
struct StackOpenTarget<'w, 's> {
    metadata: Query<'w, 's, &'static PageMetadata, (With<Stack>, Without<Retiring>)>,
    currents: Query<'w, 's, &'static crate::page_slot::Current, (With<Stack>, Without<Retiring>)>,
    placements: PagePlacementCatalog<'w, 's>,
    presentation: Projection<'w, 's>,
    parents: Query<'w, 's, &'static ChildOf>,
}

impl StackOpenTarget<'_, '_> {
    fn reveal_previous(&self, stack: Entity) -> Entity {
        self.presentation.retained(stack).unwrap_or(stack)
    }

    fn exact(&self, focus: &LayoutFocus, tab: Entity, url: &str) -> Option<Entity> {
        self.find(focus, tab, |existing| Self::same_url(url, existing))
    }

    fn retain_current_until_presented(
        &self,
        focus: &LayoutFocus,
        stack: Entity,
        commands: &mut Commands,
    ) {
        let Ok(parent) = self.parents.get(stack) else {
            return;
        };
        let Some(current) = focus.stack(parent.parent()) else {
            return;
        };
        if current == stack {
            return;
        }
        let visible = self.reveal_previous(current);
        commands.entity(stack).insert(Transition::retain(visible));
    }

    fn reusable(&self, focus: &LayoutFocus, tab: Entity, url: &str) -> Option<Entity> {
        self.exact(focus, tab, url)
            .or_else(|| self.find(focus, tab, |existing| self.placements.reuses(url, existing)))
    }

    fn find(
        &self,
        focus: &LayoutFocus,
        tab: Entity,
        matches: impl Fn(&str) -> bool,
    ) -> Option<Entity> {
        for pane in focus.leaves(tab) {
            let Ok(children) = focus.pane_children.get(pane) else {
                continue;
            };
            for stack in children.iter() {
                if self.urls(stack).into_iter().flatten().any(&matches) {
                    return Some(stack);
                }
            }
        }
        None
    }

    fn pending_exact(&self, pending: &[(String, Entity)], url: &str) -> Option<Entity> {
        pending
            .iter()
            .find(|(pending_url, _)| Self::same_url(url, pending_url))
            .map(|(_, stack)| *stack)
    }

    fn pending_reusable(&self, pending: &[(String, Entity)], url: &str) -> Option<Entity> {
        self.pending_exact(pending, url).or_else(|| {
            pending
                .iter()
                .find(|(pending_url, _)| self.placements.reuses(url, pending_url))
                .map(|(_, stack)| *stack)
        })
    }

    fn navigates(&self, stack: Entity, url: &str) -> bool {
        let Some(existing) = self.url(stack) else {
            return true;
        };
        !(Self::same_url(url, existing)
            || self.placements.group_entrypoint(url) && self.placements.same_group(url, existing))
    }

    fn same_url(left: &str, right: &str) -> bool {
        match (
            vmux_api::VmuxRoute::canonical(left),
            vmux_api::VmuxRoute::canonical(right),
        ) {
            (Some(left), Some(right)) => left == right,
            _ => left.trim_end_matches('/') == right.trim_end_matches('/'),
        }
    }

    fn url(&self, stack: Entity) -> Option<&str> {
        self.urls(stack).into_iter().flatten().next()
    }

    fn urls(&self, stack: Entity) -> [Option<&str>; 2] {
        let intent = self
            .metadata
            .get(stack)
            .ok()
            .map(|m| m.url.as_str())
            .filter(|u| !u.is_empty());
        let current = self
            .currents
            .get(stack)
            .ok()
            .map(|c| crate::page_slot::CurrentOps(c).metadata().url.as_str())
            .filter(|url| !url.is_empty());
        [intent, current]
    }

    fn is_startup(&self, stack: Entity, startup_url: &str) -> bool {
        let Some(url) = self.url(stack) else {
            return false;
        };
        match (
            vmux_api::VmuxRoute::parse(url),
            vmux_api::VmuxRoute::parse(startup_url),
        ) {
            (Some(current), Some(startup)) => current.same_page(&startup),
            _ => url.trim_end_matches('/') == startup_url.trim_end_matches('/'),
        }
    }
}

fn open_startup_url_if_no_stacks(
    active_tab_param: ActiveTabParam,
    focus: LayoutFocus,
    stack_q: Query<Entity, With<Stack>>,
    closing_primary: Query<(), (With<PrimaryWindow>, With<ClosingWindow>)>,
    focused_space: crate::space::FocusedSpace,
    mut page_open_requests: MessageWriter<PageOpenRequest>,
    mut commands: Commands,
) {
    if !closing_primary.is_empty() {
        return;
    }
    let Some(active_tab) = active_tab_param.get() else {
        return;
    };
    let (_, active_pane, _) = focus.resolve(Some(active_tab));
    let mut pending = vec![active_tab];
    while let Some(entity) = pending.pop() {
        if stack_q.contains(entity) {
            return;
        }
        if let Ok(children) = focus.all_children.get(entity) {
            pending.extend(children.iter());
        }
    }
    let Some(pane) = active_pane else {
        return;
    };
    let stack = commands
        .spawn((Stack::bundle(), LastActivatedAt::now(), ChildOf(pane)))
        .id();
    page_open_requests.write(PageOpenRequest {
        target: PageOpenTarget::Stack(stack),
        url: focused_space.resolved_startup_url(),
        request_id: None,
    });
}

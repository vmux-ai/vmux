use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::{Commands, SystemParam};
use bevy_transform::prelude::*;
use bevy_window::{ClosingWindow, PrimaryWindow};
pub use vmux_contract::layout::stack::{LiveStack, Stack, StackBundle};
use vmux_contract::store::WorkspaceStoredPlugin;
pub use vmux_contract::workspace::{ComputeFocusSet, StackCommandSet};
use vmux_ecs::LastActivatedAt;
use vmux_ecs::page::{PageManifest, PageManifestMetadata, PagePlacement};
use vmux_ecs::{PageMetadata, PageOpenRequest, PageOpenTarget};
use vmux_feature::command::CommandMessagePlugin;
#[cfg(test)]
use vmux_feature::manifest::FeaturePlugin;

pub use crate::active_pane::FocusedStack;
use crate::presentation::Transition;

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
        #[cfg(test)]
        app.add_plugins(FeaturePlugin::new(crate::Feature::MANIFEST));
        app.register_required_components::<Stack, Transform>()
            .add_plugins(CommandMessagePlugin {
                registrations: &[OpenCommandRequest::COMMAND_MESSAGE],
            })
            .add_message::<OpenRequest>()
            .add_message::<OpenCommandRequest>()
            .add_message::<PageOpenRequest>()
            .add_plugins(WorkspaceStoredPlugin::<Stack>::default())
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
                ApplyDeferred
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

fn forward_open_command(
    mut commands: PopulatedMessageReader<OpenCommandRequest>,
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
    mut reader: PopulatedMessageReader<OpenRequest>,
    active_tab_param: ActiveTabParam,
    focus: LayoutFocus,
    focused_space: crate::space::FocusedSpace,
    target: StackOpenTarget,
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
        let reusable = active_tab
            .and_then(|tab| target.resolve_reusable(&focus, tab, &pending, request.policy, &url));
        if let Some(stack) = reusable {
            if let Ok(parent) = target.parents.get(stack)
                && let Some(current) = focus.stack(parent.parent()).filter(|&c| c != stack)
            {
                let mut visible = current;
                let mut visited = Vec::new();
                for _ in 0..32 {
                    if visited.contains(&visible) {
                        break;
                    }
                    visited.push(visible);
                    let Ok(step) = target.transitions.get(visible) else {
                        break;
                    };
                    visible = step.outgoing;
                }
                commands.entity(stack).insert(Transition::from(visible));
            }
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
                .spawn((
                    StackBundle::default(),
                    LastActivatedAt::now(),
                    ChildOf(pane),
                ))
                .id();
            if let Some(mut previous) = active_stack {
                let mut visited = Vec::new();
                for _ in 0..32 {
                    if visited.contains(&previous) {
                        break;
                    }
                    visited.push(previous);
                    let Ok(step) = target.transitions.get(previous) else {
                        break;
                    };
                    previous = step.outgoing;
                }
                commands.entity(stack).insert(Transition::from(previous));
            }
            stack
        });
        commands.entity(stack).insert(
            PageManifestMetadata::from((target.manifests.iter(), url.as_str(), url.as_str())).0,
        );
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
    metadata: Query<'w, 's, &'static PageMetadata, LiveStack>,
    currents: Query<'w, 's, &'static crate::page_slot::Current, LiveStack>,
    manifests: Query<'w, 's, &'static PageManifest>,
    transitions: Query<'w, 's, &'static Transition>,
    parents: Query<'w, 's, &'static ChildOf>,
}

impl StackOpenTarget<'_, '_> {
    fn resolve_reusable(
        &self,
        focus: &LayoutFocus,
        tab: Entity,
        pending: &[(String, Entity)],
        policy: OpenPolicy,
        url: &str,
    ) -> Option<Entity> {
        let exact = |u: &str| Self::same_url(url, u);
        match policy {
            OpenPolicy::FocusExact => self
                .find(focus, tab, exact)
                .or_else(|| pending.iter().find(|(u, _)| exact(u)).map(|(_, s)| *s)),
            OpenPolicy::FocusReusable => self
                .find(focus, tab, exact)
                .or_else(|| {
                    self.find(focus, tab, |u| {
                        PagePlacement::reuses_urls(self.manifests.iter(), url, u)
                    })
                })
                .or_else(|| pending.iter().find(|(u, _)| exact(u)).map(|(_, s)| *s))
                .or_else(|| {
                    pending
                        .iter()
                        .find(|(u, _)| PagePlacement::reuses_urls(self.manifests.iter(), url, u))
                        .map(|(_, s)| *s)
                }),
            OpenPolicy::NewStack | OpenPolicy::ReplaceStartup => None,
        }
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

    fn navigates(&self, stack: Entity, url: &str) -> bool {
        let Some(existing) = self.urls(stack).into_iter().flatten().next() else {
            return true;
        };
        !(Self::same_url(url, existing)
            || PagePlacement::group_entrypoint(self.manifests.iter(), url)
                && PagePlacement::same_group(self.manifests.iter(), url, existing))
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
            .map(|c| c.metadata.url.as_str())
            .filter(|u| !u.is_empty());
        [intent, current]
    }

    fn is_startup(&self, stack: Entity, startup_url: &str) -> bool {
        let Some(url) = self.urls(stack).into_iter().flatten().next() else {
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
        .spawn((
            StackBundle::default(),
            LastActivatedAt::now(),
            ChildOf(pane),
        ))
        .id();
    page_open_requests.write(PageOpenRequest {
        target: PageOpenTarget::Stack(stack),
        url: focused_space.resolved_startup_url(),
        request_id: None,
    });
}

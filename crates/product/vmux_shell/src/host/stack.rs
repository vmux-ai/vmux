use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use bevy_transform::prelude::*;
use bevy_window::{ClosingWindow, PrimaryWindow};
use vmux_api::{CanonicalRoute, RouteMatch, RoutePattern, VmuxRoute};
pub use vmux_contract::layout::stack::{LiveStack, Stack, StackBundle};
use vmux_contract::store::WorkspaceStoredPlugin;
pub use vmux_contract::workspace::{ComputeFocusSet, StackCommandSet};
use vmux_ecs::LastActivatedAt;
use vmux_ecs::page::{PageManifest, PageManifestMetadata, PagePlacement};
use vmux_ecs::{PageMetadata, PageOpenRequest, PageOpenTarget};
use vmux_manifest::command::CommandMessagePlugin;
#[cfg(test)]
use vmux_manifest::manifest::ManifestPlugin;

pub use crate::active_pane::{ActivatePane, FocusedStack};
use crate::page_slot::Current;
use crate::presentation::Transition;
use crate::space::FocusedSpace;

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
        app.add_plugins(ManifestPlugin::new(crate::Feature::MANIFEST));
        app.register_required_components::<Stack, Transform>()
            .add_plugins(CommandMessagePlugin {
                registrations: &[OpenCommandRequest::COMMAND_MESSAGE],
            })
            .add_message::<ActivatePane>()
            .add_message::<CloseStackRequest>()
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

struct OpenStackPage {
    stack: Entity,
    spawn_in: Option<Entity>,
    outgoing: Option<Entity>,
    url: String,
    reused: bool,
}

impl Command for OpenStackPage {
    type Out = ();

    fn apply(self, world: &mut World) {
        if let Some(pane) = self.spawn_in
            && let Ok(mut entity) = world.get_entity_mut(self.stack)
        {
            entity.insert((
                StackBundle::default(),
                LastActivatedAt(vmux_ecs::UnixMillis::now().0),
                ChildOf(pane),
            ));
        }
        if let Some(mut visible) = self.outgoing {
            let mut visited = Vec::new();
            for _ in 0..32 {
                if visited.contains(&visible) {
                    break;
                }
                visited.push(visible);
                let Some(step) = world.get::<Transition>(visible) else {
                    break;
                };
                visible = step.outgoing;
            }
            if let Ok(mut entity) = world.get_entity_mut(self.stack) {
                entity.insert(Transition::from(visible));
            }
        }
        if self.reused {
            let existing = world
                .query_filtered::<(Option<&PageMetadata>, Option<&Current>), LiveStack>()
                .get(world, self.stack)
                .ok()
                .and_then(|(m, c)| {
                    m.map(|m| m.url.as_str())
                        .filter(|u| !u.is_empty())
                        .or_else(|| c.map(|c| c.metadata.url.as_str()).filter(|u| !u.is_empty()))
                })
                .map(str::to_owned);
            let navigates = existing.is_none_or(|existing| {
                let same = match (
                    VmuxRoute::try_from(self.url.as_str())
                        .ok()
                        .map(|route| VmuxRoute::from(CanonicalRoute(&route)).to_string()),
                    VmuxRoute::try_from(existing.as_str())
                        .ok()
                        .map(|route| VmuxRoute::from(CanonicalRoute(&route)).to_string()),
                ) {
                    (Some(l), Some(r)) => l == r,
                    _ => self.url.trim_end_matches('/') == existing.trim_end_matches('/'),
                };
                let mut manifests = world.query::<&PageManifest>();
                !(same
                    || PagePlacement::group_entrypoint(manifests.iter(world), &self.url)
                        && PagePlacement::same_group(manifests.iter(world), &self.url, &existing))
            });
            if navigates {
                world.write_message(PageOpenRequest {
                    target: PageOpenTarget::Stack(self.stack),
                    url: self.url,
                    request_id: None,
                });
            }
            return;
        }
        let mut manifests = world.query::<&PageManifest>();
        let metadata = PageManifestMetadata::from((
            manifests.iter(world),
            self.url.as_str(),
            self.url.as_str(),
        ))
        .0;
        if let Ok(mut entity) = world.get_entity_mut(self.stack) {
            entity.insert(metadata);
        }
        world.write_message(PageOpenRequest {
            target: PageOpenTarget::Stack(self.stack),
            url: self.url,
            request_id: None,
        });
    }
}

fn open(
    mut reader: PopulatedMessageReader<OpenRequest>,
    active_tab_param: ActiveTabParam,
    focus: LayoutFocus,
    focused_space: FocusedSpace,
    live_stacks: Query<(Option<&PageMetadata>, Option<&Current>), LiveStack>,
    parents: Query<&ChildOf>,
    manifests: Query<&PageManifest>,
    mut commands: Commands,
) {
    let mut startup_reused = false;
    let mut pending = Vec::<(String, Entity)>::new();
    for request in reader.read() {
        let (active_tab, Some(pane), active_stack) = focus.resolve(active_tab_param.get()) else {
            continue;
        };
        let startup_url = focused_space.resolved_startup_url();
        let url = request
            .url
            .clone()
            .filter(|u| !u.is_empty())
            .unwrap_or_else(|| startup_url.clone());
        let same_url = |l: &str, r: &str| match (VmuxRoute::try_from(l), VmuxRoute::try_from(r)) {
            (Ok(l), Ok(r)) => {
                VmuxRoute::from(CanonicalRoute(&l)) == VmuxRoute::from(CanonicalRoute(&r))
            }
            _ => l.trim_end_matches('/') == r.trim_end_matches('/'),
        };
        let stack_urls = |s: Entity| {
            let Ok((m, c)) = live_stacks.get(s) else {
                return [None, None];
            };
            [
                m.map(|x| x.url.as_str()).filter(|u| !u.is_empty()),
                c.map(|x| x.metadata.url.as_str()).filter(|u| !u.is_empty()),
            ]
        };
        let mut best: Option<(u8, Entity)> = None;
        if matches!(
            request.policy,
            OpenPolicy::FocusExact | OpenPolicy::FocusReusable
        ) && let Some(tab) = active_tab
        {
            let allow_group = request.policy == OpenPolicy::FocusReusable;
            let mut candidates: Vec<(u8, &str, Entity)> = Vec::new();
            for leaf in focus.leaves(tab) {
                for s in focus.pane_children.get(leaf).into_iter().flatten().copied() {
                    for u in stack_urls(s).into_iter().flatten() {
                        candidates.push((0, u, s));
                    }
                }
            }
            for (u, s) in &pending {
                candidates.push((2, u.as_str(), *s));
            }
            for (base, u, s) in candidates {
                let r = if same_url(&url, u) {
                    base
                } else if allow_group && PagePlacement::reuses_urls(manifests.iter(), &url, u) {
                    base + 1
                } else {
                    continue;
                };
                if best.is_none_or(|(cur, _)| r < cur) {
                    best = Some((r, s));
                }
            }
        }
        let (stack, spawn_in, outgoing, reused) = if let Some((_, stack)) = best {
            let outgoing = parents
                .get(stack)
                .ok()
                .and_then(|p| focus.stack(p.parent()))
                .filter(|&c| c != stack);
            focus.focus_stack(stack, &mut commands);
            (stack, None, outgoing, true)
        } else if request.policy == OpenPolicy::ReplaceStartup
            && !startup_reused
            && let Some(stack) = active_stack
            && let Some(e) = stack_urls(stack).into_iter().flatten().next()
            && if VmuxRoute::try_from(e).is_ok()
                && VmuxRoute::try_from(startup_url.as_str()).is_ok()
            {
                bool::from(RouteMatch(RoutePattern::from((e, false)), &startup_url))
            } else {
                e.trim_end_matches('/') == startup_url.trim_end_matches('/')
            }
        {
            startup_reused = true;
            (stack, None, None, false)
        } else {
            (commands.spawn_empty().id(), Some(pane), active_stack, false)
        };
        if !reused {
            pending.push((url.clone(), stack));
        }
        commands.queue(OpenStackPage {
            stack,
            spawn_in,
            outgoing,
            url,
            reused,
        });
    }
}

fn open_startup_url_if_no_stacks(
    active_tab_param: ActiveTabParam,
    focus: LayoutFocus,
    stack_q: Query<Entity, With<Stack>>,
    closing_primary: Query<(), (With<PrimaryWindow>, With<ClosingWindow>)>,
    focused_space: FocusedSpace,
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
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(pane),
        ))
        .id();
    page_open_requests.write(PageOpenRequest {
        target: PageOpenTarget::Stack(stack),
        url: focused_space.resolved_startup_url(),
        request_id: None,
    });
}

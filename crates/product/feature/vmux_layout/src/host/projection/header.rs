use bevy::ecs::system::{Commands, SystemParam};
use bevy::prelude::Changed;
use bevy::prelude::*;
use bevy_cef::prelude::HostWindow;
use vmux_api::bookmark::{BookmarkNode, BookmarkStateEvent};
use vmux_ecs::PageMetadata;
use vmux_ecs::event::team::TeamUiState;
use vmux_ecs::page::{AddressContribution, PageManifest};
use vmux_feature::manifest::{FeatureManifest, FeatureManifestOps};

use crate::cef::LayoutCef;
use crate::event::{HeaderState, StackNavigationState};
use crate::hosted_page::StackSurface;
use crate::state::LayoutUiState;

use super::{BookmarkProjection, LayoutUiProjectionSet, StackProjection};
use vmux_ecs::team::TeamProjection;

pub(super) struct HeaderPlugin;

impl Plugin for HeaderPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(address_request)
            .add_systems(PostUpdate, project.in_set(LayoutUiProjectionSet::Derive))
            .add_systems(PostUpdate, publish.in_set(LayoutUiProjectionSet::Publish));
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq)]
pub(super) struct HeaderProjection(pub(super) HeaderState);

#[derive(Component)]
struct HeaderSource(Option<Entity>);

#[cfg(test)]
#[derive(Resource, Default)]
pub(super) struct HeaderBuilds(pub(super) u32);

impl HeaderState {
    pub(super) fn from_projections(
        stacks: &StackNavigationState,
        bookmarks: &BookmarkStateEvent,
        team: &TeamUiState,
    ) -> Self {
        let active = stacks.stacks.iter().find(|stack| stack.is_active).cloned();
        let user = team.members.iter().find(|member| member.is_user).cloned();
        let agents = team
            .members
            .iter()
            .filter(|member| !member.is_user)
            .cloned()
            .collect();
        let Some(url) = active
            .as_ref()
            .map(|stack| stack.url.as_str())
            .filter(|url| !url.is_empty())
        else {
            return Self {
                metadata: active.as_ref().map(|row| PageMetadata {
                    title: row.title.clone(),
                    url: row.url.clone(),
                    icon: row.icon.clone(),
                    bg_color: row.bg_color.clone(),
                }),
                active,
                user,
                agents,
                profiles: team.profiles.clone(),
                ..Default::default()
            };
        };
        let bookmarked = bookmarks.roots.iter().any(|node| match node {
            BookmarkNode::Entry(bookmark) => bookmark.metadata.url == url,
            BookmarkNode::Folder(folder) => folder
                .children
                .iter()
                .any(|bookmark| bookmark.metadata.url == url),
        }) || bookmarks
            .pins
            .iter()
            .any(|pin| pin.metadata.url == url && pin.bookmarked);
        let pinned_uuid = bookmarks
            .pins
            .iter()
            .find(|pin| pin.metadata.url == url)
            .map(|pin| pin.uuid.clone());
        Self {
            address: None,
            metadata: active.as_ref().map(|row| PageMetadata {
                title: row.title.clone(),
                url: row.url.clone(),
                icon: row.icon.clone(),
                bg_color: row.bg_color.clone(),
            }),
            active,
            bookmarked,
            pinned_uuid,
            user,
            agents,
            profiles: team.profiles.clone(),
            workflows: Vec::new(),
            active_workflow: None,
            privacy_masked: false,
        }
    }
}

#[derive(SystemParam)]
struct HeaderChanges<'w, 's> {
    sources: Query<
        'w,
        's,
        (),
        Or<(
            Changed<AddressContribution>,
            Changed<PageMetadata>,
            Changed<PageManifest>,
            Changed<FeatureManifest>,
            Changed<vmux_ecs::ActiveWorkflowRun>,
            Changed<vmux_ecs::browser::SensitivePaneMask>,
            Changed<ChildOf>,
            Changed<HostWindow>,
        )>,
    >,
    addresses: RemovedComponents<'w, 's, AddressContribution>,
    metadata: RemovedComponents<'w, 's, PageMetadata>,
    routes: RemovedComponents<'w, 's, PageManifest>,
    manifests: RemovedComponents<'w, 's, FeatureManifest>,
    sensitive_masks: RemovedComponents<'w, 's, vmux_ecs::browser::SensitivePaneMask>,
    parents: RemovedComponents<'w, 's, ChildOf>,
    windows: RemovedComponents<'w, 's, HostWindow>,
    stacks: RemovedComponents<'w, 's, StackProjection>,
    bookmarks: RemovedComponents<'w, 's, BookmarkProjection>,
    team: RemovedComponents<'w, 's, TeamProjection>,
}

impl HeaderChanges<'_, '_> {
    fn take(&mut self) -> bool {
        let addresses = self.addresses.read().count() > 0;
        let metadata = self.metadata.read().count() > 0;
        let routes = self.routes.read().count() > 0;
        let manifests = self.manifests.read().count() > 0;
        let sensitive_masks = self.sensitive_masks.read().count() > 0;
        let parents = self.parents.read().count() > 0;
        let windows = self.windows.read().count() > 0;
        let stacks = self.stacks.read().count() > 0;
        let bookmarks = self.bookmarks.read().count() > 0;
        let team = self.team.read().count() > 0;
        !self.sources.is_empty()
            || addresses
            || metadata
            || routes
            || manifests
            || sensitive_masks
            || parents
            || windows
            || stacks
            || bookmarks
            || team
    }
}

#[derive(SystemParam)]
struct HeaderAddresses<'w, 's> {
    pages: Query<'w, 's, (&'static AddressContribution, &'static PageMetadata)>,
    routes: Query<'w, 's, &'static PageManifest>,
    manifests: Query<'w, 's, &'static FeatureManifest>,
}

impl HeaderAddresses<'_, '_> {
    fn current(&self, owner: Entity) -> Option<vmux_api::address::PageAddress> {
        let (address, metadata) = self.pages.get(owner).ok()?;
        if address.0.url != metadata.url {
            return None;
        }
        let mut contribution = address.0.clone();
        if contribution.current.label.is_empty() && contribution.current.label_key.is_empty() {
            let mut route = None;
            let mut specificity = None;
            for candidate in &self.routes {
                let pattern = vmux_api::RoutePattern::new(candidate.route, candidate.owns_subtree);
                if !pattern.matches(&metadata.url) {
                    continue;
                }
                let rank = pattern.specificity(&metadata.url);
                if route.is_none() || rank >= specificity {
                    route = Some(candidate);
                    specificity = rank;
                }
            }
            if let Some(route) = route {
                contribution.current = vmux_api::address::AddressOption {
                    label: route.title.to_string(),
                    label_key: route.title_message_id.unwrap_or_default().to_string(),
                    icon: route.icon,
                    intent: Some(vmux_api::address::AddressIntent::Navigate {
                        url: route.url.to_string(),
                    }),
                    ..Default::default()
                };
            }
        }
        if contribution.views.is_empty() {
            contribution.views = self.options(&contribution.contextual);
        }
        Some(contribution)
    }

    fn options(
        &self,
        contextual: &[vmux_api::address::AddressOption],
    ) -> Vec<vmux_api::address::AddressOption> {
        let mut options = Vec::new();
        for mut option in FeatureManifestOps::address_options(self.manifests.iter()) {
            if let Some(vmux_api::address::AddressIntent::Navigate { url }) = &option.intent {
                for candidate in contextual {
                    let Some(vmux_api::address::AddressIntent::Navigate { url: target }) =
                        &candidate.intent
                    else {
                        continue;
                    };
                    if vmux_api::RoutePattern::new(url, true).matches(target) {
                        option = candidate.clone();
                        break;
                    }
                }
            }
            options.push(option);
        }
        for candidate in contextual {
            if !options
                .iter()
                .any(|option| option.intent == candidate.intent)
            {
                options.push(candidate.clone());
            }
        }
        options
    }
}

#[derive(SystemParam)]
struct ToolbarWorkflows<'w, 's> {
    manifests: Query<'w, 's, &'static FeatureManifest>,
    active: Query<'w, 's, &'static vmux_ecs::ActiveWorkflowRun>,
}

impl ToolbarWorkflows<'_, '_> {
    fn active_run(&self) -> Option<vmux_api::workflow::ActiveWorkflowRunRow> {
        self.active.iter().find_map(|run| run.0.clone())
    }

    fn collect(&self, active_url: &str) -> Vec<vmux_api::workflow::WorkflowRow> {
        let mut items = Vec::new();
        for manifest in &self.manifests {
            for workflow in &manifest.workflows {
                if !workflow.exposed_in_pane_menu() || !workflow.matches_url(active_url) {
                    continue;
                }
                let title = if workflow.title_message_id.is_empty() {
                    workflow.title.clone()
                } else {
                    vmux_ui::i18n::translate(&workflow.title_message_id)
                };
                let description = if workflow.description_message_id.is_empty() {
                    workflow.description.clone()
                } else {
                    vmux_ui::i18n::translate(&workflow.description_message_id)
                };
                items.push(vmux_api::workflow::WorkflowRow {
                    id: workflow.id.clone(),
                    slash: workflow.slash.clone(),
                    title,
                    description,
                    icon: workflow.icon.clone(),
                    default_tools: workflow.default_tools.clone(),
                    optional_tools: workflow.optional_tools.clone(),
                    background: workflow.execution
                        == vmux_feature::manifest::WorkflowExecution::BackgroundOneShot,
                });
            }
            for tool in &manifest.tools {
                let Some(action) = &tool.pane_action else {
                    continue;
                };
                if !action.matches_url(active_url) {
                    continue;
                }
                let title = if action.title_message_id.is_empty() {
                    action.title.clone()
                } else {
                    vmux_ui::i18n::translate(&action.title_message_id)
                };
                let description = if action.description_message_id.is_empty() {
                    action.description.clone()
                } else {
                    vmux_ui::i18n::translate(&action.description_message_id)
                };
                items.push(vmux_api::workflow::WorkflowRow {
                    id: format!("tool:{}", tool.name),
                    slash: tool.name.clone(),
                    title,
                    description,
                    icon: action.icon.clone(),
                    default_tools: vec![tool.name.clone()],
                    optional_tools: action.optional_tools.clone(),
                    background: action.execution
                        == vmux_feature::manifest::WorkflowExecution::BackgroundOneShot,
                });
            }
        }
        items.sort_by(|first, second| first.id.cmp(&second.id));
        items
    }
}

#[derive(SystemParam)]
struct HeaderSurface<'w, 's> {
    focus: crate::stack::FocusedStack<'w, 's>,
    surfaces: StackSurface<'w, 's>,
    scope: crate::window::WindowScope<'w, 's>,
    sensitive_masks: Query<'w, 's, (), With<vmux_ecs::browser::SensitivePaneMask>>,
}

impl HeaderSurface<'_, '_> {
    fn active(&self) -> Option<Entity> {
        self.focus.stack.and_then(|stack| {
            self.surfaces
                .incoming(stack)
                .or_else(|| self.surfaces.current(stack))
        })
    }

    fn current(&self) -> Option<Entity> {
        self.focus
            .stack
            .and_then(|stack| self.surfaces.current(stack))
    }

    fn is_changed(&self) -> bool {
        self.focus.is_changed()
    }

    fn contains(&self, layout: Entity, owner: Entity) -> bool {
        self.scope.contains(layout, owner)
    }

    fn is_privacy_masked(&self, layout: Entity, active: Option<Entity>, active_url: &str) -> bool {
        active
            .filter(|owner| self.scope.contains(layout, *owner))
            .is_some_and(|owner| self.sensitive_masks.contains(owner))
            || vmux_ecs::browser::SensitiveUrl(active_url).is_sensitive()
    }
}

fn project(
    layouts: Query<
        (
            Entity,
            Option<Ref<StackProjection>>,
            Option<Ref<BookmarkProjection>>,
            Option<Ref<TeamProjection>>,
            Option<&HeaderProjection>,
            Option<&HeaderSource>,
        ),
        With<LayoutCef>,
    >,
    addresses: HeaderAddresses,
    toolbar_workflows: ToolbarWorkflows,
    mut changes: HeaderChanges,
    surface: HeaderSurface,
    #[cfg(test)] mut builds: Option<ResMut<HeaderBuilds>>,
    mut commands: Commands,
) {
    let empty_stacks = StackNavigationState::default();
    let empty_bookmarks = BookmarkStateEvent::default();
    let empty_team = TeamUiState::default();
    let active = surface.active();
    let changed = changes.take() || surface.is_changed();
    let active_workflow = toolbar_workflows.active_run();
    for (entity, stacks, bookmarks, team, current, source) in &layouts {
        if current.is_some()
            && source.is_some_and(|source| source.0 == active)
            && !changed
            && !stacks.as_ref().is_some_and(Ref::is_changed)
            && !bookmarks.as_ref().is_some_and(Ref::is_changed)
            && !team.as_ref().is_some_and(Ref::is_changed)
        {
            continue;
        }
        #[cfg(test)]
        if let Some(builds) = builds.as_deref_mut() {
            builds.0 += 1;
        }
        let stacks = stacks
            .as_ref()
            .map(|projection| &projection.0)
            .unwrap_or(&empty_stacks);
        let bookmarks = bookmarks
            .as_ref()
            .map(|projection| &projection.0)
            .unwrap_or(&empty_bookmarks);
        let team = team
            .as_ref()
            .map(|projection| &projection.0)
            .unwrap_or(&empty_team);
        let mut next = HeaderProjection(HeaderState::from_projections(stacks, bookmarks, team));
        let active_url = next
            .0
            .active
            .as_ref()
            .map(|row| row.url.as_str())
            .unwrap_or_default();
        next.0.workflows = toolbar_workflows.collect(active_url);
        next.0.active_workflow = active_workflow.clone();
        next.0.privacy_masked = surface.is_privacy_masked(entity, active, active_url);
        if let Some(owner) = active
            && surface.contains(entity, owner)
            && let Some(contribution) = addresses.current(owner)
        {
            next.0.address = Some(contribution);
        }
        if current != Some(&next) {
            commands.entity(entity).insert(next);
        }
        if source.is_none_or(|source| source.0 != active) {
            commands.entity(entity).insert(HeaderSource(active));
        }
    }
}

fn address_request(
    event: On<vmux_ecs::UiEvent<vmux_api::address::PageAddressRequest>>,
    layouts: Query<&HeaderProjection, With<LayoutCef>>,
    addresses: Query<(&AddressContribution, &PageMetadata)>,
    surface: HeaderSurface,
    mut commands: Commands,
) {
    let request = &event.payload;
    let Ok(header) = layouts.get(event.page) else {
        return;
    };
    let Some(address) = &header.0.address else {
        return;
    };
    if !address.accepts(request) {
        return;
    }
    let Some(owner) = surface.current() else {
        return;
    };
    if owner.to_bits() != request.owner || !surface.contains(event.page, owner) {
        return;
    }
    let Ok((current, metadata)) = addresses.get(owner) else {
        return;
    };
    if !current.0.accepts(request) || metadata.url != request.url {
        return;
    }
    commands.trigger(vmux_ecs::page::AddressIntentRequest {
        entity: owner,
        revision: request.revision,
        url: request.url.clone(),
        intent: request.intent.clone(),
    });
}

fn publish(
    projections: Query<(Entity, &HeaderProjection), Changed<HeaderProjection>>,
    mut commands: Commands,
) {
    for (entity, projection) in &projections {
        commands.trigger(vmux_ecs::UiStateWrite::<LayoutUiState>::from_event(
            entity,
            &projection.0,
        ));
    }
}

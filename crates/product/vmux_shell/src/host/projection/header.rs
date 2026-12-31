use bevy_app::prelude::*;
use bevy_ecs::prelude::Changed;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_ecs::system::Commands;
use vmux_api::address::{AddressIntent, AddressOption, PageAddressAcceptance, PageAddressRequest};
use vmux_api::bookmark::{BookmarkNode, BookmarkStateEvent};
use vmux_api::workflow::WorkflowRow;
use vmux_api::{RouteMatch, RoutePattern};
use vmux_cef::prelude::HostWindow;
use vmux_contract::ActiveWorkflowRun;
use vmux_contract::browser::{SensitivePaneMask, SensitiveUrl};
use vmux_contract::event::team::TeamUiState;
use vmux_contract::page::{AddressContribution, AddressIntentRequest};
use vmux_contract::team::TeamProjection;
use vmux_ecs::page::PageManifest;
use vmux_ecs::{PageMetadata, UiEvent, UiIpcEventPlugin, UiStateWrite};
use vmux_manifest::manifest::{
    AddressOptions, FeatureManifest, PaneContextMatch, WorkflowExecution, WorkflowSurface,
};
use vmux_ui::i18n;

use crate::cef::LayoutCef;
use crate::event::{HeaderState, StackNavigationState};
use crate::hosted_page::StackSurface;
use crate::stack::FocusedStack;
use crate::state::LayoutUiState;
use crate::window::WindowScope;

use super::{BookmarkProjection, LayoutUiProjectionSet, StackProjection};

pub(super) struct HeaderPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum HeaderDeriveSet {
    Detect,
    Base,
    BaseFlush,
    Enrich,
}

impl Plugin for HeaderPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<HeaderRevision>()
            .add_plugins(UiIpcEventPlugin::<PageAddressRequest>::default())
            .add_observer(address_request)
            .configure_sets(
                PostUpdate,
                (
                    HeaderDeriveSet::Detect,
                    HeaderDeriveSet::Base,
                    HeaderDeriveSet::BaseFlush,
                    HeaderDeriveSet::Enrich,
                )
                    .chain()
                    .in_set(LayoutUiProjectionSet::Derive),
            )
            .add_systems(
                PostUpdate,
                (detect_page_changes, detect_window_changes).in_set(HeaderDeriveSet::Detect),
            )
            .add_systems(PostUpdate, project_base.in_set(HeaderDeriveSet::Base))
            .add_systems(PostUpdate, ApplyDeferred.in_set(HeaderDeriveSet::BaseFlush))
            .add_systems(PostUpdate, project_address.in_set(HeaderDeriveSet::Enrich))
            .add_systems(PostUpdate, publish.in_set(LayoutUiProjectionSet::Publish));
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq)]
pub(super) struct HeaderProjection(pub(super) HeaderState);

#[derive(Component)]
struct HeaderSource(Option<Entity>);

#[derive(Resource, Default)]
struct HeaderRevision(u64);

#[derive(Component)]
struct HeaderRevisionSeen(u64);

#[derive(Component)]
struct HeaderDraft {
    state: HeaderState,
    active: Option<Entity>,
}

#[cfg(test)]
#[derive(Resource, Default)]
pub(super) struct HeaderBuilds(pub(super) u32);

impl From<(&StackNavigationState, &BookmarkStateEvent, &TeamUiState)> for HeaderState {
    fn from(
        (stacks, bookmarks, team): (&StackNavigationState, &BookmarkStateEvent, &TeamUiState),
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

#[derive(QueryData)]
struct LayoutHeaderData {
    entity: Entity,
    stacks: Option<Ref<'static, StackProjection>>,
    bookmarks: Option<Ref<'static, BookmarkProjection>>,
    team: Option<Ref<'static, TeamProjection>>,
    current: Option<&'static HeaderProjection>,
    source: Option<&'static HeaderSource>,
    seen: Option<&'static HeaderRevisionSeen>,
}

fn detect_page_changes(
    sources: Query<
        (),
        Or<(
            Changed<AddressContribution>,
            Changed<PageMetadata>,
            Changed<PageManifest>,
            Changed<FeatureManifest>,
            Changed<ActiveWorkflowRun>,
            Changed<SensitivePaneMask>,
            Changed<ChildOf>,
            Changed<HostWindow>,
        )>,
    >,
    mut addresses: RemovedComponents<AddressContribution>,
    mut metadata: RemovedComponents<PageMetadata>,
    mut routes: RemovedComponents<PageManifest>,
    mut manifests: RemovedComponents<FeatureManifest>,
    mut sensitive_masks: RemovedComponents<SensitivePaneMask>,
    mut revision: ResMut<HeaderRevision>,
) {
    let addresses_removed = addresses.read().count() > 0;
    let metadata_removed = metadata.read().count() > 0;
    let routes_removed = routes.read().count() > 0;
    let manifests_removed = manifests.read().count() > 0;
    let masks_removed = sensitive_masks.read().count() > 0;
    if !sources.is_empty()
        || addresses_removed
        || metadata_removed
        || routes_removed
        || manifests_removed
        || masks_removed
    {
        revision.0 = revision.0.wrapping_add(1);
    }
}

fn detect_window_changes(
    mut parents: RemovedComponents<ChildOf>,
    mut windows: RemovedComponents<HostWindow>,
    mut stacks: RemovedComponents<StackProjection>,
    mut bookmarks: RemovedComponents<BookmarkProjection>,
    mut team: RemovedComponents<TeamProjection>,
    focus: FocusedStack,
    mut revision: ResMut<HeaderRevision>,
) {
    let parents_removed = parents.read().count() > 0;
    let windows_removed = windows.read().count() > 0;
    let stacks_removed = stacks.read().count() > 0;
    let bookmarks_removed = bookmarks.read().count() > 0;
    let team_removed = team.read().count() > 0;
    if parents_removed
        || windows_removed
        || stacks_removed
        || bookmarks_removed
        || team_removed
        || focus.is_changed()
    {
        revision.0 = revision.0.wrapping_add(1);
    }
}

fn project_base(
    layouts: Query<LayoutHeaderData, With<LayoutCef>>,
    revision: Res<HeaderRevision>,
    focus: FocusedStack,
    surfaces: StackSurface,
    manifests: Query<&FeatureManifest>,
    active_runs: Query<&ActiveWorkflowRun>,
    #[cfg(test)] mut builds: Option<ResMut<HeaderBuilds>>,
    mut commands: Commands,
) {
    let empty_stacks = StackNavigationState::default();
    let empty_bookmarks = BookmarkStateEvent::default();
    let empty_team = TeamUiState::default();
    let active = focus
        .stack
        .and_then(|stack| surfaces.incoming(stack).or_else(|| surfaces.current(stack)));
    let active_workflow = active_runs.iter().find_map(|run| run.0.clone());
    for LayoutHeaderDataItem {
        entity,
        stacks,
        bookmarks,
        team,
        current,
        source,
        seen,
    } in &layouts
    {
        let changed = seen.is_none_or(|seen| seen.0 != revision.0);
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
        let stacks = stacks.as_ref().map_or(&empty_stacks, |p| &p.0);
        let bookmarks = bookmarks.as_ref().map_or(&empty_bookmarks, |p| &p.0);
        let team = team.as_ref().map_or(&empty_team, |p| &p.0);
        let mut state = HeaderState::from((stacks, bookmarks, team));
        let active_url = state.active.as_ref().map_or("", |row| row.url.as_str());
        let localized = |fallback: &str, key: &str| {
            if key.is_empty() {
                fallback.to_string()
            } else {
                i18n::translate(key)
            }
        };
        let mut workflows = Vec::new();
        for manifest in &manifests {
            for workflow in &manifest.workflows {
                let exposed = workflow.surfaces.contains(&WorkflowSurface::PaneAgentMenu)
                    || workflow.surfaces.contains(&WorkflowSurface::BrowserToolbar);
                if !exposed || !PaneContextMatch::from((workflow, active_url)).0 {
                    continue;
                }
                workflows.push(WorkflowRow {
                    id: workflow.id.clone(),
                    slash: workflow.slash.clone(),
                    title: localized(&workflow.title, &workflow.title_message_id),
                    description: localized(&workflow.description, &workflow.description_message_id),
                    icon: workflow.icon.clone(),
                    default_tools: workflow.default_tools.clone(),
                    optional_tools: workflow.optional_tools.clone(),
                    background: workflow.execution == WorkflowExecution::BackgroundOneShot,
                });
            }
            for tool in &manifest.tools {
                let Some(action) = tool
                    .pane_action
                    .as_ref()
                    .filter(|a| PaneContextMatch::from((*a, active_url)).0)
                else {
                    continue;
                };
                workflows.push(WorkflowRow {
                    id: format!("tool:{}", tool.name),
                    slash: tool.name.clone(),
                    title: localized(&action.title, &action.title_message_id),
                    description: localized(&action.description, &action.description_message_id),
                    icon: action.icon.clone(),
                    default_tools: vec![tool.name.clone()],
                    optional_tools: action.optional_tools.clone(),
                    background: action.execution == WorkflowExecution::BackgroundOneShot,
                });
            }
        }
        workflows.sort_by(|first, second| first.id.cmp(&second.id));
        state.workflows = workflows;
        state.active_workflow = active_workflow.clone();
        state.privacy_masked = bool::from(SensitiveUrl(active_url));
        commands.entity(entity).insert((
            HeaderDraft { state, active },
            HeaderRevisionSeen(revision.0),
        ));
        if source.is_none_or(|source| source.0 != active) {
            commands.entity(entity).insert(HeaderSource(active));
        }
    }
}

fn project_address(
    drafts: Populated<(Entity, &HeaderDraft, Option<&HeaderProjection>), With<LayoutCef>>,
    scope: WindowScope,
    pages: Query<(&AddressContribution, &PageMetadata)>,
    routes: Query<&PageManifest>,
    manifests: Query<&FeatureManifest>,
    sensitive_masks: Query<(), With<SensitivePaneMask>>,
    mut commands: Commands,
) {
    for (entity, draft, current) in &drafts {
        commands.entity(entity).remove::<HeaderDraft>();
        let mut next = draft.state.clone();
        if let Some(owner) = draft.active
            && scope.contains(entity, owner)
        {
            if sensitive_masks.contains(owner) {
                next.privacy_masked = true;
            }
            if let Ok((address, metadata)) = pages.get(owner)
                && address.0.url == metadata.url
            {
                let mut contribution = address.0.clone();
                if contribution.current.label.is_empty()
                    && contribution.current.label_key.is_empty()
                {
                    let mut route = None;
                    let mut specificity = None;
                    for candidate in &routes {
                        let pattern = RoutePattern::from((candidate.route, candidate.owns_subtree));
                        if bool::from(RouteMatch(pattern, &metadata.url)) {
                            let rank =
                                Option::<(bool, usize)>::from(RouteMatch(pattern, &metadata.url));
                            if route.is_none() || rank >= specificity {
                                route = Some(candidate);
                                specificity = rank;
                            }
                        }
                    }
                    if let Some(route) = route {
                        contribution.current = AddressOption {
                            label: route.title.to_string(),
                            label_key: route.title_message_id.unwrap_or_default().to_string(),
                            icon: route.icon,
                            intent: Some(AddressIntent::Navigate {
                                url: route.url.to_string(),
                            }),
                            ..Default::default()
                        };
                    }
                }
                if contribution.views.is_empty() {
                    let mut options = Vec::new();
                    for mut option in manifests.iter().collect::<AddressOptions>().0 {
                        if let Some(AddressIntent::Navigate { url }) = &option.intent {
                            for candidate in &contribution.contextual {
                                if let Some(AddressIntent::Navigate { url: target }) =
                                    &candidate.intent
                                    && bool::from(RouteMatch(
                                        RoutePattern::from((url.as_str(), true)),
                                        target,
                                    ))
                                {
                                    option = candidate.clone();
                                    break;
                                }
                            }
                        }
                        options.push(option);
                    }
                    for candidate in &contribution.contextual {
                        if !options.iter().any(|o| o.intent == candidate.intent) {
                            options.push(candidate.clone());
                        }
                    }
                    contribution.views = options;
                }
                next.address = Some(contribution);
            }
        }
        let next = HeaderProjection(next);
        if current != Some(&next) {
            commands.entity(entity).insert(next);
        }
    }
}

fn address_request(
    event: On<UiEvent<PageAddressRequest>>,
    layouts: Query<&HeaderProjection, With<LayoutCef>>,
    addresses: Query<(&AddressContribution, &PageMetadata)>,
    focus: FocusedStack,
    surfaces: StackSurface,
    scope: WindowScope,
    mut commands: Commands,
) {
    let request = &event.payload;
    let Ok(header) = layouts.get(event.page) else {
        return;
    };
    let Some(address) = &header.0.address else {
        return;
    };
    if !bool::from(PageAddressAcceptance(address, request)) {
        return;
    }
    let Some(owner) = focus.stack.and_then(|stack| surfaces.current(stack)) else {
        return;
    };
    if owner.to_bits() != request.owner || !scope.contains(event.page, owner) {
        return;
    }
    let Ok((current, metadata)) = addresses.get(owner) else {
        return;
    };
    if !bool::from(PageAddressAcceptance(&current.0, request)) || metadata.url != request.url {
        return;
    }
    commands.trigger(AddressIntentRequest {
        entity: owner,
        revision: request.revision,
        url: request.url.clone(),
        intent: request.intent.clone(),
    });
}

fn publish(
    projections: Populated<(Entity, &HeaderProjection), Changed<HeaderProjection>>,
    mut commands: Commands,
) {
    for (entity, projection) in &projections {
        commands.trigger(UiStateWrite::<LayoutUiState>::from_event(
            entity,
            &projection.0,
        ));
    }
}

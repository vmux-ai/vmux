use bevy_app::{App, Plugin, PostUpdate};
use bevy_ecs::prelude::{
    ChildOf, Commands, Component, Entity, IntoScheduleConfigs, On, Query, With,
};
use bevy_ecs::system::SystemParam;
use vmux_api::address::{
    AddressCrumb, AddressEffect, AddressIntent, AddressOption, PageAddress, PageAddressPublish,
    PageAddressUiState, PageAddressUiStatePatch,
};

use crate::page::{AddressContribution, AddressIntentRequest, HostsPage, PageManifest};
use crate::ui::{UiEvent, UiIpcEventPlugin};
use crate::{PageMetadata, PageOpenRequest, PageOpenTarget, Revision, UiStatePlugin, UiStateWrite};

pub struct AddressPlugin;

impl Plugin for AddressPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiStatePlugin::<PageAddressUiState>::with_post_update_flush())
            .add_message::<PageOpenRequest>()
            .add_plugins(UiIpcEventPlugin::<(PageAddressPublish,)>::default())
            .add_observer(publish)
            .add_observer(activate)
            .add_systems(
                PostUpdate,
                (retain, project).chain().in_set(AddressProjectionSet),
            );
    }
}

#[crate::system_set]
pub struct AddressProjectionSet;

#[derive(Component)]
struct RouteAddress(PageAddress);

#[derive(Component, Default)]
pub(crate) struct EffectRevision(Revision);

#[derive(Component, Clone, Copy, Debug)]
pub struct AddressScope(vmux_api::RoutePattern<'static>);

impl AddressScope {
    pub fn subtree(url: &'static str) -> Self {
        Self(vmux_api::RoutePattern::new(url, true))
    }
}

impl From<&PageManifest> for AddressOption {
    fn from(page: &PageManifest) -> Self {
        Self {
            label: page.title.to_string(),
            label_key: page.title_message_id.unwrap_or_default().to_string(),
            icon: page.icon,
            intent: Some(AddressIntent::Navigate {
                url: page.url.to_string(),
            }),
            ..Default::default()
        }
    }
}

#[derive(SystemParam)]
struct AddressRoutes<'w, 's> {
    pages: Query<'w, 's, &'static PageManifest>,
    commands: Commands<'w, 's>,
}

impl AddressRoutes<'_, '_> {
    fn current(&self, url: &str) -> Option<AddressOption> {
        let mut selected = None;
        let mut specificity = None;
        for page in &self.pages {
            let pattern = vmux_api::RoutePattern::new(page.route, page.owns_subtree);
            if !pattern.matches(url) {
                continue;
            }
            let rank = pattern.specificity(url);
            if selected.is_none() || rank > specificity {
                selected = Some(AddressOption::from(page));
                specificity = rank;
            }
        }
        selected
    }

    fn accepts(&self, entry: &AddressOption, url: &str) -> bool {
        let Some(AddressIntent::Navigate { url: base }) = &entry.intent else {
            return true;
        };
        for page in &self.pages {
            if (page.url == base || page.route == base)
                && vmux_api::RoutePattern::new(page.route, page.owns_subtree).matches(url)
            {
                return true;
            }
        }
        base == url
    }

    fn parents(&self, url: &str, current: &AddressOption) -> Vec<AddressCrumb> {
        let Some(route) = vmux_api::VmuxRoute::parse(url) else {
            return Vec::new();
        };
        let mut parents = Vec::new();
        let root = format!("vmux://{}", route.host());
        for (index, _) in route.path().match_indices('/') {
            let path = if index == 0 {
                "/"
            } else {
                route.path().get(..index).unwrap_or_default()
            };
            let parent = format!("{root}{path}");
            let Some(entry) = self.current(&parent) else {
                continue;
            };
            if entry.intent == current.intent
                || !matches!(&entry.intent, Some(AddressIntent::Navigate { url }) if url == &parent)
            {
                continue;
            }
            if parents
                .iter()
                .any(|crumb: &AddressCrumb| crumb.entry.intent == entry.intent)
            {
                continue;
            }
            parents.push(AddressCrumb {
                entry,
                ..Default::default()
            });
        }
        parents
    }
}

fn retain(
    pages: Query<
        (
            Entity,
            &PageMetadata,
            Option<&AddressContribution>,
            Option<&RouteAddress>,
            Option<&AddressScope>,
        ),
        With<HostsPage>,
    >,
    mut commands: Commands,
) {
    for (owner, metadata, current, automatic, scope) in &pages {
        if let Some(current) = current
            && current.0.url != metadata.url
            && let Some(address) = current.0.for_navigation(&metadata.url)
        {
            commands
                .entity(owner)
                .remove::<RouteAddress>()
                .insert(AddressContribution(address.clone()));
            commands.trigger(UiStateWrite::<PageAddressUiState>::from_event(
                owner,
                &PageAddressUiStatePatch {
                    address: Some(address),
                    ..Default::default()
                },
            ));
            continue;
        }
        if let Some(current) = current
            && automatic.is_none()
            && current.0.url != metadata.url
            && let Some(scope) = scope
            && scope.0.matches(&current.0.url)
            && scope.0.matches(&metadata.url)
        {
            let mut address = current.0.clone();
            address.url.clone_from(&metadata.url);
            address.revision = address.revision.saturating_add(1);
            commands
                .entity(owner)
                .insert(AddressContribution(address.clone()));
            commands.trigger(UiStateWrite::<PageAddressUiState>::from_event(
                owner,
                &PageAddressUiStatePatch {
                    address: Some(address),
                    ..Default::default()
                },
            ));
            continue;
        }
        if let Some(current) = current
            && automatic.is_none()
            && current.0.url != metadata.url
            && current.0.document_url() == metadata.url.split('#').next().unwrap_or_default()
        {
            let mut address = current.0.clone();
            address.url.clone_from(&metadata.url);
            address.revision = address.revision.saturating_add(1);
            commands
                .entity(owner)
                .insert(AddressContribution(address.clone()));
            commands.trigger(UiStateWrite::<PageAddressUiState>::from_event(
                owner,
                &PageAddressUiStatePatch {
                    address: Some(address),
                    ..Default::default()
                },
            ));
            continue;
        }
    }
}

fn project(
    mut routes: AddressRoutes,
    pages: Query<
        (
            Entity,
            &PageMetadata,
            Option<&AddressContribution>,
            Option<&RouteAddress>,
            Option<&AddressScope>,
        ),
        With<HostsPage>,
    >,
) {
    for (owner, metadata, current, automatic, _) in &pages {
        if let Some(current) = current
            && current.0.url == metadata.url
            && automatic.is_none_or(|automatic| automatic.0 != current.0)
        {
            if automatic.is_some() {
                routes.commands.entity(owner).remove::<RouteAddress>();
            }
            continue;
        }
        let Some(current_route) = routes.current(&metadata.url) else {
            continue;
        };
        let mut address = PageAddress {
            owner: owner.to_bits(),
            url: metadata.url.clone(),
            fixed: routes.parents(&metadata.url, &current_route),
            current: current_route,
            ..Default::default()
        };
        address.revision = current.map_or(1, |current| current.0.revision);
        if current.is_some_and(|current| current.0 == address) {
            continue;
        }
        if current.is_some() {
            address.revision = address.revision.saturating_add(1);
        }
        routes
            .commands
            .entity(owner)
            .insert((RouteAddress(address.clone()), AddressContribution(address)));
    }
}

fn publish(
    event: On<UiEvent<PageAddressPublish>>,
    pages: Query<(&PageMetadata, Option<&AddressContribution>)>,
    mut routes: AddressRoutes,
) {
    let owner = event.page;
    let Ok((metadata, current)) = pages.get(owner) else {
        return;
    };
    if !event.payload.address.url.is_empty() && event.payload.address.url != metadata.url {
        return;
    }
    let mut address = event.payload.address.clone();
    address.url = metadata.url.clone();
    if !routes.accepts(&address.current, &metadata.url)
        && let Some(current_route) = routes.current(&metadata.url)
    {
        address.fixed = routes.parents(&metadata.url, &current_route);
        address.current = current_route;
    }
    address.owner = owner.to_bits();
    address.revision = current.map_or(1, |current| current.0.revision);
    if current.is_some_and(|current| current.0 == address) {
        return;
    }
    if current.is_some() {
        address.revision = address.revision.saturating_add(1);
    }
    routes
        .commands
        .entity(owner)
        .remove::<RouteAddress>()
        .insert(AddressContribution(address.clone()));
    routes
        .commands
        .trigger(UiStateWrite::<PageAddressUiState>::from_event(
            owner,
            &PageAddressUiStatePatch {
                address: Some(address),
                ..Default::default()
            },
        ));
}

fn activate(
    event: On<AddressIntentRequest>,
    mut addresses: Query<(&AddressContribution, &mut EffectRevision)>,
    parents: Query<&ChildOf>,
    mut commands: Commands,
) {
    let Ok((address, mut sequence)) = addresses.get_mut(event.entity) else {
        return;
    };
    if address.0.revision != event.revision || address.0.url != event.url {
        return;
    }
    if let AddressIntent::Navigate { url } = &event.intent {
        if let Ok(parent) = parents.get(event.entity) {
            commands.write_message(PageOpenRequest {
                target: PageOpenTarget::Stack(parent.parent()),
                url: url.clone(),
                request_id: None,
            });
        }
    } else {
        sequence.0 = sequence.0.saturating_next();
        commands.trigger(UiStateWrite::<PageAddressUiState>::from_event(
            event.entity,
            &PageAddressUiStatePatch {
                effect: Some(AddressEffect {
                    revision: sequence.0.0,
                    owner: event.entity.to_bits(),
                    url: event.url.clone(),
                    address_revision: event.revision,
                    intent: event.intent.clone(),
                }),
                ..Default::default()
            },
        ));
    }
}

#[cfg(test)]
mod tests;

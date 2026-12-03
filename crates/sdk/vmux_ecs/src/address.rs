use bevy_app::{App, Plugin, PostUpdate};
use bevy_cef::prelude::{UiEventPlugin, UiInput};
use bevy_ecs::prelude::{
    ChildOf, Commands, Component, Entity, IntoScheduleConfigs, On, Query, SystemSet, With,
};
use vmux_api::address::{
    AddressEffect, AddressIntent, AddressOption, PageAddress, PageAddressPublish,
    PageAddressUiState, PageAddressUiStatePatch,
};

use crate::page::{AddressContribution, AddressIntentRequest, HostsPage, PageManifest};
use crate::{PageMetadata, PageOpenRequest, PageOpenTarget, Revision, UiStatePlugin, UiStateWrite};

pub struct AddressPlugin;

impl Plugin for AddressPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiStatePlugin::<PageAddressUiState>::with_post_update_flush())
            .add_message::<PageOpenRequest>()
            .add_plugins(UiEventPlugin::<(PageAddressPublish,)>::default())
            .add_observer(publish)
            .add_observer(activate)
            .add_systems(
                PostUpdate,
                (retain, project).chain().in_set(AddressProjectionSet),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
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

    fn advance(&self, address: &PageAddress, url: &str) -> Option<PageAddress> {
        if !self.0.matches(&address.url) || !self.0.matches(url) {
            return None;
        }
        let mut next = address.clone();
        next.url = url.to_string();
        next.revision = next.revision.saturating_add(1);
        Some(next)
    }
}

type Sources<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PageMetadata,
        Option<&'static AddressContribution>,
        Option<&'static RouteAddress>,
        Option<&'static AddressScope>,
    ),
    With<HostsPage>,
>;

fn retain(pages: Sources, mut commands: Commands) {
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
            && let Some(address) = scope.and_then(|scope| scope.advance(&current.0, &metadata.url))
        {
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

fn project(routes: Query<&PageManifest>, pages: Sources, mut commands: Commands) {
    for (owner, metadata, current, automatic, _) in &pages {
        if let Some(current) = current
            && current.0.url == metadata.url
            && automatic.is_none_or(|automatic| automatic.0 != current.0)
        {
            if automatic.is_some() {
                commands.entity(owner).remove::<RouteAddress>();
            }
            continue;
        }
        let mut route = None;
        let mut specificity = None;
        for candidate in &routes {
            let pattern = vmux_api::RoutePattern::new(candidate.route, candidate.owns_subtree);
            if !pattern.matches(&metadata.url) {
                continue;
            }
            let rank = pattern.specificity(&metadata.url);
            if route.is_none() || rank > specificity {
                route = Some(candidate);
                specificity = rank;
            }
        }
        let Some(route) = route else {
            continue;
        };
        let mut address = PageAddress {
            owner: owner.to_bits(),
            url: metadata.url.clone(),
            current: AddressOption {
                label: route.title.to_string(),
                label_key: route.title_message_id.unwrap_or_default().to_string(),
                icon: route.icon,
                intent: Some(AddressIntent::Navigate {
                    url: route.url.to_string(),
                }),
                ..Default::default()
            },
            ..Default::default()
        };
        address.revision = current.map_or(1, |current| current.0.revision);
        if current.is_some_and(|current| current.0 == address) {
            continue;
        }
        if current.is_some() {
            address.revision = address.revision.saturating_add(1);
        }
        commands
            .entity(owner)
            .insert((RouteAddress(address.clone()), AddressContribution(address)));
    }
}

fn publish(
    event: On<UiInput<PageAddressPublish>>,
    pages: Query<(&PageMetadata, Option<&AddressContribution>)>,
    mut commands: Commands,
) {
    let owner = event.webview;
    let Ok((metadata, current)) = pages.get(owner) else {
        return;
    };
    if !event.payload.address.url.is_empty() && event.payload.address.url != metadata.url {
        return;
    }
    let mut address = event.payload.address.clone();
    address.url = metadata.url.clone();
    address.owner = owner.to_bits();
    address.revision = current.map_or(1, |current| current.0.revision);
    if current.is_some_and(|current| current.0 == address) {
        return;
    }
    if current.is_some() {
        address.revision = address.revision.saturating_add(1);
    }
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

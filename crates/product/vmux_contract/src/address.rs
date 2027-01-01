use crate::address_scope::RegisteredAddressScope;
use bevy_app::{App, Plugin, PostUpdate};
use bevy_ecs::prelude::{
    ChildOf, Commands, Component, Entity, EntityEvent, IntoScheduleConfigs, On, Query, With,
};
use vmux_api::address::{
    AddressCrumb, AddressEffect, AddressIntent, AddressOption, PageAddress, PageAddressPublish,
    PageAddressUiState, PageAddressUiStatePatch,
};
use vmux_api::{RouteMatch, RoutePattern, VmuxRoute};
use vmux_ecs::page::{HostsPage, PageManifest};
use vmux_ecs::ui::{UiEvent, UiIpcEventPlugin};
use vmux_ecs::{
    PageMetadata, PageOpenRequest, PageOpenTarget, Revision, UiStatePlugin, UiStateWrite,
};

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

#[vmux_ecs::system_set]
pub struct AddressProjectionSet;

#[derive(Component, Clone, Debug, PartialEq)]
#[require(EffectRevision)]
pub struct AddressContribution(pub PageAddress);

#[derive(EntityEvent, Clone)]
pub struct AddressIntentRequest {
    #[event_target]
    pub entity: Entity,
    pub revision: u64,
    pub url: String,
    pub intent: AddressIntent,
}

#[derive(Component)]
struct RouteAddress(PageAddress);

#[derive(Component, Default)]
pub(crate) struct EffectRevision(Revision);

#[derive(Component, Clone, Copy, Debug)]
pub struct AddressScope(pub RoutePattern<'static>);

impl From<&'static str> for AddressScope {
    fn from(url: &'static str) -> Self {
        Self(RoutePattern::from((url, true)))
    }
}

fn retain(
    scopes: Query<&RegisteredAddressScope>,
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
            && let Ok(address) = PageAddress::try_from((&current.0, metadata.url.as_str()))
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
        let in_scope = scope.is_some_and(|scope| {
            bool::from(RouteMatch(
                scope.0,
                current.map(|c| c.0.url.as_str()).unwrap_or_default(),
            )) && bool::from(RouteMatch(scope.0, &metadata.url))
        }) || scopes.iter().any(|registered| {
            bool::from(RouteMatch(
                registered.0,
                current.map(|c| c.0.url.as_str()).unwrap_or_default(),
            )) && bool::from(RouteMatch(registered.0, &metadata.url))
        });
        if let Some(current) = current
            && automatic.is_none()
            && current.0.url != metadata.url
            && in_scope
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
            && <&str>::from(&current.0) == metadata.url.split('#').next().unwrap_or_default()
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
    manifests: Query<&PageManifest>,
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
    let resolve = |url: &str| {
        manifests
            .iter()
            .filter_map(|page| {
                let pattern = RoutePattern::from((page.route, page.owns_subtree));
                bool::from(RouteMatch(pattern, url)).then(|| {
                    (
                        Option::<(bool, usize)>::from(RouteMatch(pattern, url)),
                        AddressOption {
                            label: page.title.to_string(),
                            label_key: page.title_message_id.unwrap_or_default().to_string(),
                            icon: page.icon,
                            intent: Some(AddressIntent::Navigate {
                                url: page.url.to_string(),
                            }),
                            ..Default::default()
                        },
                    )
                })
            })
            .max_by(|(left, _), (right, _)| left.cmp(right))
            .map(|(_, option)| option)
    };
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
        let Some(current_route) = resolve(&metadata.url) else {
            continue;
        };
        let mut fixed = Vec::new();
        if let Ok(route) = VmuxRoute::try_from(metadata.url.as_str()) {
            let root = format!("vmux://{}", route.as_ref().host_str().unwrap_or_default());
            for (index, _) in route.as_ref().path().match_indices('/') {
                let path = if index == 0 {
                    "/"
                } else {
                    route.as_ref().path().get(..index).unwrap_or_default()
                };
                let parent = format!("{root}{path}");
                let Some(entry) = resolve(&parent) else {
                    continue;
                };
                if entry.intent == current_route.intent
                    || !matches!(&entry.intent, Some(AddressIntent::Navigate { url }) if url == &parent)
                    || fixed
                        .iter()
                        .any(|crumb: &AddressCrumb| crumb.entry.intent == entry.intent)
                {
                    continue;
                }
                fixed.push(AddressCrumb {
                    entry,
                    ..Default::default()
                });
            }
        }
        let mut address = PageAddress {
            owner: owner.to_bits(),
            url: metadata.url.clone(),
            fixed,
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
        commands
            .entity(owner)
            .insert((RouteAddress(address.clone()), AddressContribution(address)));
    }
}

fn publish(
    event: On<UiEvent<PageAddressPublish>>,
    pages: Query<(&PageMetadata, Option<&AddressContribution>)>,
    manifests: Query<&PageManifest>,
    mut commands: Commands,
) {
    let owner = event.page;
    let Ok((metadata, current)) = pages.get(owner) else {
        return;
    };
    if !event.payload.address.url.is_empty() && event.payload.address.url != metadata.url {
        return;
    }
    let resolve = |url: &str| {
        manifests
            .iter()
            .filter_map(|page| {
                let pattern = RoutePattern::from((page.route, page.owns_subtree));
                bool::from(RouteMatch(pattern, url)).then(|| {
                    (
                        Option::<(bool, usize)>::from(RouteMatch(pattern, url)),
                        AddressOption {
                            label: page.title.to_string(),
                            label_key: page.title_message_id.unwrap_or_default().to_string(),
                            icon: page.icon,
                            intent: Some(AddressIntent::Navigate {
                                url: page.url.to_string(),
                            }),
                            ..Default::default()
                        },
                    )
                })
            })
            .max_by(|(left, _), (right, _)| left.cmp(right))
            .map(|(_, option)| option)
    };
    let mut address = event.payload.address.clone();
    address.url = metadata.url.clone();
    let accepted = match &address.current.intent {
        Some(AddressIntent::Navigate { url: base }) => {
            base == &metadata.url
                || manifests.iter().any(|page| {
                    (page.url == base || page.route == base)
                        && bool::from(RouteMatch(
                            RoutePattern::from((page.route, page.owns_subtree)),
                            &metadata.url,
                        ))
                })
        }
        _ => true,
    };
    if !accepted && let Some(current_route) = resolve(&metadata.url) {
        let mut fixed = Vec::new();
        if let Ok(route) = VmuxRoute::try_from(metadata.url.as_str()) {
            let root = format!("vmux://{}", route.as_ref().host_str().unwrap_or_default());
            for (index, _) in route.as_ref().path().match_indices('/') {
                let path = if index == 0 {
                    "/"
                } else {
                    route.as_ref().path().get(..index).unwrap_or_default()
                };
                let parent = format!("{root}{path}");
                let Some(entry) = resolve(&parent) else {
                    continue;
                };
                if entry.intent == current_route.intent
                    || !matches!(&entry.intent, Some(AddressIntent::Navigate { url }) if url == &parent)
                    || fixed
                        .iter()
                        .any(|crumb: &AddressCrumb| crumb.entry.intent == entry.intent)
                {
                    continue;
                }
                fixed.push(AddressCrumb {
                    entry,
                    ..Default::default()
                });
            }
        }
        address.fixed = fixed;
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
        sequence.0.0 = sequence.0.0.saturating_add(1);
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

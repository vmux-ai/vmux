use std::marker::PhantomData;

use crate::channel::wire::{RouteMatch, RouteSpecificity};
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{
    Changed, Commands, Component, Entity, Has, IntoScheduleConfigs, Name, Query, With,
};

use super::{HostedPage, HostsPage, PageManifest};
use crate::{PageMetadata, PageOpenSet};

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
        let world = app.world_mut();
        if let Some(mut existing) = world
            .query::<&mut HostedUiManifest<M>>()
            .iter_mut(world)
            .next()
        {
            existing.page = self.manifest;
        } else {
            world.spawn((
                Name::new("Hosted UI manifest"),
                HostedUiManifest::<M> {
                    page: self.manifest,
                    marker: PhantomData,
                },
            ));
        }
        app.add_plugins(crate::page::PageManifestPlugin::new(self.manifest).hosted(hosted))
            .add_systems(
                Update,
                sync_hosted_view::<M>.after(PageOpenSet::HandleKnownPages),
            );
    }
}

#[derive(Component)]
struct HostedUiManifest<M> {
    page: PageManifest,
    marker: PhantomData<fn() -> M>,
}

fn sync_hosted_view<M: Component + Default>(
    manifests: Query<&HostedUiManifest<M>>,
    views: Query<(Entity, &PageMetadata, Has<M>), (With<HostsPage>, Changed<PageMetadata>)>,
    mut commands: Commands,
) {
    let Some(manifest) = manifests.iter().next() else {
        return;
    };
    for (entity, page, marked) in &views {
        match (
            RouteSpecificity::from(RouteMatch {
                pattern_url: manifest.page.url,
                owns_subtree: manifest.page.owns_subtree,
                candidate: &page.url,
            })
            .0
            .is_some(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::PagePlacement;

    #[derive(Component, Default)]
    struct HostedView;

    #[test]
    fn hosted_ui_registration_preserves_exact_and_subtree_route_scopes() {
        for subtree in [false, true] {
            let page = PageManifest {
                route: "vmux://debug/",
                url: "vmux://debug/",
                asset_host: "debug",
                owns_subtree: subtree,
                title: "Debug",
                title_message_id: None,
                replaces_command: None,
                keywords: &[],
                icon: None,
                command_bar: true,
                startup: false,
                reports_title: false,
                placement: PagePlacement::DEFAULT,
            };
            let mut app = App::new();
            app.add_plugins(HostedUiPlugin::<HostedView>::new(page));
            let mut hosts = app.world_mut().query::<&HostedPage>();
            assert!(hosts.iter(app.world()).any(|host| {
                RouteSpecificity::from(RouteMatch {
                    pattern_url: host.url,
                    owns_subtree: host.owns_subtree,
                    candidate: "vmux://debug/",
                })
                .0
                .is_some()
            }));
            assert_eq!(
                hosts.iter(app.world()).any(|host| {
                    RouteSpecificity::from(RouteMatch {
                        pattern_url: host.url,
                        owns_subtree: host.owns_subtree,
                        candidate: "vmux://debug/panel",
                    })
                    .0
                    .is_some()
                }),
                subtree,
            );
            assert!(!hosts.iter(app.world()).any(|host| {
                RouteSpecificity::from(RouteMatch {
                    pattern_url: host.url,
                    owns_subtree: host.owns_subtree,
                    candidate: "vmux://debugger/panel",
                })
                .0
                .is_some()
            }));
        }
    }

    #[test]
    fn hosted_marker_tracks_the_page_that_the_view_currently_hosts() {
        let page = PageManifest {
            route: "vmux://services/",
            url: "vmux://services/",
            asset_host: "services",
            owns_subtree: false,
            title: "Services",
            title_message_id: None,
            replaces_command: None,
            keywords: &[],
            icon: None,
            command_bar: true,
            startup: false,
            reports_title: false,
            placement: PagePlacement::DEFAULT,
        };
        let mut app = App::new();
        app.world_mut().spawn((
            Name::new("Hosted UI manifest"),
            HostedUiManifest::<HostedView> {
                page,
                marker: PhantomData,
            },
        ));
        app.add_systems(Update, sync_hosted_view::<HostedView>);
        let view = app
            .world_mut()
            .spawn((
                HostsPage,
                PageMetadata {
                    url: "vmux://services/".into(),
                    ..Default::default()
                },
            ))
            .id();

        app.update();
        assert!(app.world().get::<HostedView>(view).is_some());

        app.world_mut().get_mut::<PageMetadata>(view).unwrap().url = "git://".into();
        app.update();
        assert!(app.world().get::<HostedView>(view).is_none());
    }
}

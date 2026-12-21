use bevy_app::{App, Plugin, PreStartup};
use bevy_ecs::prelude::*;
use bevy_ecs::world::EntityRef;

pub use dependency::PageClaimDirty;
use dependency::{PageDependencyPlugin, ReactivePageDependency};
pub use entry::{PagePlacement, PageRegistration, PageRegistrationOps};

use crate::{Instance, Page, PageScope};

mod dependency;
mod entry;

pub struct PagePlugin {
    registration: PageRegistration,
    aliases: Vec<&'static Page>,
    dependencies: Vec<fn(&mut App)>,
}

impl Plugin for PagePlugin {
    fn build(&self, app: &mut App) {
        for dependency in &self.dependencies {
            dependency(app);
        }
        let registration = self.registration;
        let aliases = self.aliases.clone();
        app.add_systems(PreStartup, move |mut commands: Commands| {
            let mut document_urls = Vec::new();
            let mut spawn_registration = |entry: PageRegistration| {
                commands.spawn((entry, entry.page.page_permissions()));
                let doc_url = entry.page.document_url();
                if doc_url != entry.page.url && !document_urls.contains(&doc_url) {
                    document_urls.push(doc_url);
                    commands.spawn(vmux_api::UiEventPermissions {
                        url: doc_url,
                        owns_subtree: entry.page.owns_subtree,
                        permissions: entry.page.permissions,
                    });
                }
            };
            spawn_registration(registration);
            for alias in &aliases {
                spawn_registration(PageRegistration {
                    page: alias,
                    ..registration
                });
            }
        });
    }

    fn is_unique(&self) -> bool {
        false
    }
}

impl PagePlugin {
    pub fn in_pane(page: &'static Page) -> Self {
        Self::new(page, PagePlacement::Pane)
    }

    pub fn as_layout(page: &'static Page) -> Self {
        Self::new(page, PagePlacement::Layout)
    }

    pub fn as_modal(page: &'static Page) -> Self {
        Self::new(page, PagePlacement::Modal)
    }

    pub fn takes<C: Component + Clone>(mut self) -> Self {
        self.registration.instance = Some(Self::read::<C>);
        self.registration.instance_present = Some(Self::has::<C>);
        self.dependencies.push(Self::track_dependency::<C>);
        self
    }

    pub fn takes_reactive<C: Component + Clone>(mut self) -> Self {
        self.registration.instance = Some(Self::read::<C>);
        self.registration.instance_changed = Some(Self::changed::<C>);
        self.registration.instance_present = Some(Self::has::<C>);
        self.dependencies.push(Self::track_reactive_dependency::<C>);
        self
    }

    pub fn claims<C: Component>(mut self) -> Self {
        self.registration.claim = Some(Self::has::<C>);
        self.dependencies.push(Self::track_dependency::<C>);
        self
    }

    pub fn with_alias(mut self, page: &'static Page) -> Self {
        self.aliases.push(page);
        self
    }

    pub fn with_setup(mut self, setup: fn(&mut App)) -> Self {
        self.dependencies.push(setup);
        self
    }

    fn new(page: &'static Page, placement: PagePlacement) -> Self {
        Self {
            registration: PageRegistration {
                page,
                placement,
                instance: None,
                instance_changed: None,
                instance_present: None,
                claim: None,
            },
            aliases: Vec::new(),
            dependencies: Vec::new(),
        }
    }

    fn track_dependency<C: Component>(app: &mut App) {
        if !app.is_plugin_added::<PageDependencyPlugin<C>>() {
            app.add_plugins(PageDependencyPlugin::<C>(std::marker::PhantomData));
        }
    }

    fn track_reactive_dependency<C: Component>(app: &mut App) {
        Self::track_dependency::<C>(app);
        if !app.world().contains_resource::<ReactivePageDependency<C>>() {
            app.insert_resource(ReactivePageDependency::<C>(std::marker::PhantomData));
        }
    }

    fn read<C: Component + Clone>(entity: EntityRef<'_>) -> Instance {
        let Some(value) = entity.get::<C>().cloned() else {
            return Instance::default();
        };
        Instance::from(move |scope: PageScope<'_>| scope.provide(value))
    }

    fn has<C: Component>(entity: EntityRef<'_>) -> bool {
        entity.contains::<C>()
    }

    fn changed<C: Component>(entity: EntityRef<'_>) -> bool {
        entity
            .get_ref::<C>()
            .is_some_and(|value| value.is_changed())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Component, Clone)]
    struct Context(u8);

    #[derive(Component)]
    struct Claimed;

    #[derive(Component)]
    struct Unrelated;

    fn page() -> dioxus_core::Element {
        dioxus_core::VNode::empty()
    }

    static TEST_PAGE: Page = Page::pane("vmux://test/", page);

    #[test]
    fn reactive_takes_tracks_context_changes_without_a_manual_revision() {
        let registration = PagePlugin::in_pane(&TEST_PAGE)
            .takes_reactive::<Context>()
            .registration;
        let mut world = World::new();
        let entity = world.spawn(Context(1)).id();

        assert!(PageRegistrationOps(registration).instance_changed(world.entity(entity)));
        assert!(PageRegistrationOps(registration).instance_present(world.entity(entity)));
        world.clear_trackers();
        assert!(!PageRegistrationOps(registration).instance_changed(world.entity(entity)));

        world.entity_mut(entity).insert(Context(2));
        assert!(PageRegistrationOps(registration).instance_changed(world.entity(entity)));
        assert!(PageRegistrationOps(registration).instance_present(world.entity(entity)));
        assert_eq!(world.get::<Context>(entity).unwrap().0, 2);
        world.clear_trackers();
        world.entity_mut(entity).insert(Unrelated);
        assert!(!PageRegistrationOps(registration).instance_changed(world.entity(entity)));
        assert!(PageRegistrationOps(registration).instance_present(world.entity(entity)));
        world.entity_mut(entity).remove::<Context>();
        assert!(!PageRegistrationOps(registration).instance_present(world.entity(entity)));
    }

    #[test]
    fn only_contextual_registrations_depend_on_archetype_changes() {
        assert!(
            !PageRegistrationOps(PagePlugin::in_pane(&TEST_PAGE).registration)
                .archetype_sensitive()
        );
        assert!(
            PageRegistrationOps(
                PagePlugin::in_pane(&TEST_PAGE)
                    .takes::<Context>()
                    .registration
            )
            .archetype_sensitive()
        );
        assert!(
            PageRegistrationOps(
                PagePlugin::in_pane(&TEST_PAGE)
                    .claims::<Claimed>()
                    .registration
            )
            .archetype_sensitive()
        );
    }

    #[test]
    fn reactive_dependency_marks_only_changed_entities_for_rediscovery() {
        let mut app = App::new();
        app.add_plugins(PagePlugin::in_pane(&TEST_PAGE).takes_reactive::<Context>());
        let entity = app.world_mut().spawn(Context(1)).id();

        app.update();
        assert!(app.world().get::<PageClaimDirty>(entity).is_some());
        app.world_mut()
            .entity_mut(entity)
            .remove::<PageClaimDirty>();
        app.world_mut().get_mut::<Context>(entity).unwrap().0 = 2;

        app.update();

        assert!(app.world().get::<PageClaimDirty>(entity).is_some());
    }

    #[test]
    fn instance_and_claim_dependencies_are_both_installed() {
        let mut app = App::new();

        app.add_plugins(
            PagePlugin::in_pane(&TEST_PAGE)
                .takes_reactive::<Context>()
                .claims::<Claimed>(),
        );

        assert!(app.is_plugin_added::<PageDependencyPlugin<Context>>());
        assert!(
            app.world()
                .contains_resource::<ReactivePageDependency<Context>>()
        );
        assert!(app.is_plugin_added::<PageDependencyPlugin<Claimed>>());
    }

    #[test]
    fn alias_pages_share_placement_and_context_with_primary_registration() {
        static ALIAS_PAGE: Page = Page::pane("vmux://test/alias", page);
        let mut app = App::new();
        app.add_plugins(
            PagePlugin::in_pane(&TEST_PAGE)
                .takes::<Context>()
                .with_alias(&ALIAS_PAGE),
        );
        app.update();
        let registrations: Vec<_> = app
            .world_mut()
            .query::<&PageRegistration>()
            .iter(app.world())
            .copied()
            .collect();
        assert_eq!(registrations.len(), 2);
        assert!(
            registrations
                .iter()
                .any(|reg| reg.page.url == TEST_PAGE.url)
        );
        assert!(
            registrations
                .iter()
                .any(|reg| reg.page.url == ALIAS_PAGE.url)
        );
        assert!(
            registrations
                .iter()
                .all(|reg| PageRegistrationOps(*reg).archetype_sensitive())
        );
    }

    #[test]
    fn with_setup_runs_during_plugin_build() {
        #[derive(Component)]
        struct SetupMarker;

        let mut app = App::new();
        app.add_plugins(PagePlugin::in_pane(&TEST_PAGE).with_setup(|app| {
            app.world_mut().spawn(SetupMarker);
        }));
        assert_eq!(
            app.world_mut()
                .query::<&SetupMarker>()
                .iter(app.world())
                .count(),
            1
        );
    }
}

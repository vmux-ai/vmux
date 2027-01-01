use std::marker::PhantomData;

use bevy_app::{App, Plugin, PreStartup};
use bevy_ecs::component::ComponentId;
use bevy_ecs::prelude::*;
use bevy_ecs::world::EntityRef;
use vmux_ui::page::{PageComponentCatalog, PageRegistration as UiPageRegistration};

use dependency::{PageDependencyPlugin, ReactivePageDependency};
use entry::ReadInstance;
pub use entry::{CatalogPage, PageCatalog, PagePlacement, PageRegistration, PageRegistrationId};

use crate::{Instance, Page, PageScope};

mod dependency;
mod entry;

pub struct PagePlugin {
    page: &'static Page,
    placement: PagePlacement,
    instance: Option<ReadInstance>,
    instance_component: Option<fn(&mut World) -> ComponentId>,
    instance_reactive: bool,
    claim_component: Option<fn(&mut World) -> ComponentId>,
    aliases: Vec<&'static Page>,
    contract_permissions: Vec<&'static [&'static str]>,
    dependencies: Vec<fn(&mut App)>,
}

impl Plugin for PagePlugin {
    fn build(&self, app: &mut App) {
        if let Some(install) = self.page.contract {
            install(app);
        }
        for alias in &self.aliases {
            if let Some(install) = alias.contract {
                install(app);
            }
        }
        for dependency in &self.dependencies {
            dependency(app);
        }
        app.init_non_send::<PageCatalog>();
        app.init_non_send::<PageComponentCatalog>();
        let claim = self
            .claim_component
            .map(|register| register(app.world_mut()));
        let instance_component = self
            .instance_component
            .map(|register| register(app.world_mut()));
        let mut entries = Vec::with_capacity(1 + self.aliases.len());
        let mut register_page = |page: &'static Page| {
            let id = {
                let mut catalog = app.world_mut().non_send_mut::<PageCatalog>();
                let id = PageRegistrationId(catalog.registrations.len());
                catalog.registrations.push((page, self.instance));
                id
            };
            let slot = {
                let mut catalog = app.world_mut().non_send_mut::<PageComponentCatalog>();
                let slot = catalog.registered.len();
                catalog.registered.push(page.component);
                slot
            };
            (
                page,
                slot,
                PageRegistration {
                    id,
                    url: page.url,
                    document_url: page.document_url.unwrap_or(page.url),
                    title: page.title,
                    reports_title: page.reports_title,
                    owns_subtree: page.owns_subtree,
                    transparent: page.transparent,
                    placement: self.placement,
                    claim,
                    instance_component,
                    instance_reactive: self.instance_reactive,
                },
            )
        };
        entries.push(register_page(self.page));
        for alias in &self.aliases {
            entries.push(register_page(alias));
        }
        let contract_permissions = self.contract_permissions.clone();
        app.add_systems(PreStartup, move |mut commands: Commands| {
            let mut document_urls = Vec::new();
            for &(page, slot, registration) in &entries {
                commands.spawn((
                    registration,
                    vmux_api::UiEventPermissions::from(page),
                    UiPageRegistration {
                        url: page.url,
                        title: page.title,
                        owns_subtree: page.owns_subtree,
                        slot,
                    },
                ));
                for &permissions in &contract_permissions {
                    commands.spawn(vmux_api::UiEventPermissions {
                        url: page.url,
                        owns_subtree: page.owns_subtree,
                        permissions,
                    });
                }
                let doc_url = page.document_url.unwrap_or(page.url);
                if doc_url != page.url && !document_urls.contains(&doc_url) {
                    document_urls.push(doc_url);
                    commands.spawn(vmux_api::UiEventPermissions {
                        url: doc_url,
                        owns_subtree: page.owns_subtree,
                        permissions: page.permissions,
                    });
                    for &permissions in &contract_permissions {
                        commands.spawn(vmux_api::UiEventPermissions {
                            url: doc_url,
                            owns_subtree: page.owns_subtree,
                            permissions,
                        });
                    }
                }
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
        self.instance = Some(Self::read::<C>);
        self.instance_component = Some(World::register_component::<C>);
        self.dependencies.push(Self::track_dependency::<C>);
        self
    }

    pub fn takes_reactive<C: Component + Clone>(mut self) -> Self {
        self.instance = Some(Self::read::<C>);
        self.instance_component = Some(World::register_component::<C>);
        self.instance_reactive = true;
        self.dependencies.push(Self::track_reactive_dependency::<C>);
        self
    }

    pub fn claims<C: Component>(mut self) -> Self {
        self.claim_component = Some(World::register_component::<C>);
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

    #[cfg(feature = "host")]
    pub fn with_contract<S: vmux_api::UiStateSet, E: vmux_api::UiEventSet>(mut self) -> Self {
        self.contract_permissions
            .push(vmux_api::UiContractPermissions::<S, E>::PERMISSIONS);
        self.dependencies.push(Self::register_ui_contract::<S, E>);
        self
    }

    fn new(page: &'static Page, placement: PagePlacement) -> Self {
        Self {
            page,
            placement,
            instance: None,
            instance_component: None,
            instance_reactive: false,
            claim_component: None,
            aliases: Vec::new(),
            contract_permissions: Vec::new(),
            dependencies: Vec::new(),
        }
    }

    #[cfg(feature = "host")]
    fn register_ui_contract<S: vmux_api::UiStateSet, E: vmux_api::UiEventSet>(app: &mut App) {
        app.add_plugins(vmux_ecs::UiPlugin::<S, E>::default());
    }

    fn track_dependency<C: Component>(app: &mut App) {
        if !app.is_plugin_added::<PageDependencyPlugin<C>>() {
            app.add_plugins(PageDependencyPlugin::<C>(PhantomData));
        }
    }

    fn track_reactive_dependency<C: Component>(app: &mut App) {
        Self::track_dependency::<C>(app);
        if !app.world().contains_resource::<ReactivePageDependency<C>>() {
            app.insert_resource(ReactivePageDependency::<C>(PhantomData));
        }
    }

    fn read<C: Component + Clone>(entity: EntityRef<'_>) -> Instance {
        let Some(value) = entity.get::<C>().cloned() else {
            return Instance::default();
        };
        Instance::from(move |scope: PageScope<'_>| (&scope).extend([value]))
    }
}

#[cfg(test)]
mod tests {
    use bevy_ecs::change_detection::Tick;

    use super::*;

    fn instance_changed(
        registration: PageRegistration,
        entity: EntityRef<'_>,
        last_run: Tick,
        this_run: Tick,
    ) -> bool {
        registration.instance_reactive
            && registration
                .instance_component
                .and_then(|component| entity.get_change_ticks_by_id(component))
                .is_some_and(|ticks| ticks.is_changed(last_run, this_run))
    }

    fn instance_present(registration: PageRegistration, entity: EntityRef<'_>) -> bool {
        registration
            .instance_component
            .is_some_and(|component| entity.contains_id(component))
    }

    fn archetype_sensitive(registration: PageRegistration) -> bool {
        registration.instance_component.is_some() || registration.claim.is_some()
    }

    #[derive(Component, Clone)]
    struct Context(u8);

    #[derive(Component)]
    struct Claimed;

    #[derive(Component)]
    struct Unrelated;

    fn page() -> dioxus_core::Element {
        dioxus_core::VNode::empty()
    }

    static TEST_PAGE: Page = Page {
        url: "vmux://test/",
        component: page,
        ..Page::DEFAULT
    };

    #[test]
    fn reactive_takes_tracks_context_changes_without_a_manual_revision() {
        let mut app = App::new();
        app.add_plugins(PagePlugin::in_pane(&TEST_PAGE).takes_reactive::<Context>());
        app.update();
        let registration = *app
            .world_mut()
            .query::<&PageRegistration>()
            .single(app.world())
            .unwrap();
        let world = app.world_mut();
        let entity = world.spawn(Context(1)).id();

        let last_run = world.last_change_tick();
        let this_run = world.read_change_tick();
        assert!(instance_changed(
            registration,
            world.entity(entity),
            last_run,
            this_run
        ));
        assert!(instance_present(registration, world.entity(entity)));
        world.clear_trackers();
        let last_run = world.last_change_tick();
        let this_run = world.read_change_tick();
        assert!(!instance_changed(
            registration,
            world.entity(entity),
            last_run,
            this_run
        ));

        world.entity_mut(entity).insert(Context(2));
        let last_run = world.last_change_tick();
        let this_run = world.read_change_tick();
        assert!(instance_changed(
            registration,
            world.entity(entity),
            last_run,
            this_run
        ));
        assert!(instance_present(registration, world.entity(entity)));
        assert_eq!(world.get::<Context>(entity).unwrap().0, 2);
        world.clear_trackers();
        world.entity_mut(entity).insert(Unrelated);
        let last_run = world.last_change_tick();
        let this_run = world.read_change_tick();
        assert!(!instance_changed(
            registration,
            world.entity(entity),
            last_run,
            this_run
        ));
        assert!(instance_present(registration, world.entity(entity)));
        world.entity_mut(entity).remove::<Context>();
        assert!(!instance_present(registration, world.entity(entity)));
    }

    #[test]
    fn only_contextual_registrations_depend_on_archetype_changes() {
        let registration_of = |plugin: PagePlugin| {
            let mut app = App::new();
            app.add_plugins(plugin);
            app.update();
            *app.world_mut()
                .query::<&PageRegistration>()
                .single(app.world())
                .unwrap()
        };
        assert!(!archetype_sensitive(registration_of(PagePlugin::in_pane(
            &TEST_PAGE
        ))));
        assert!(archetype_sensitive(registration_of(
            PagePlugin::in_pane(&TEST_PAGE).takes::<Context>()
        )));
        assert!(archetype_sensitive(registration_of(
            PagePlugin::in_pane(&TEST_PAGE).claims::<Claimed>()
        )));
    }

    #[test]
    fn reactive_dependency_marks_only_changed_entities_for_rediscovery() {
        let mut app = App::new();
        app.add_plugins(PagePlugin::in_pane(&TEST_PAGE).takes_reactive::<Context>());
        let entity = app.world_mut().spawn(Context(1)).id();

        app.update();
        assert!(
            app.world()
                .get::<vmux_ecs::Dirty<PageRegistration>>(entity)
                .is_some()
        );
        app.world_mut()
            .entity_mut(entity)
            .remove::<vmux_ecs::Dirty<PageRegistration>>();
        app.world_mut().get_mut::<Context>(entity).unwrap().0 = 2;

        app.update();

        assert!(
            app.world()
                .get::<vmux_ecs::Dirty<PageRegistration>>(entity)
                .is_some()
        );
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
        static ALIAS_PAGE: Page = Page {
            url: "vmux://test/alias",
            component: page,
            ..Page::DEFAULT
        };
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
        assert!(registrations.iter().any(|reg| reg.url == TEST_PAGE.url));
        assert!(registrations.iter().any(|reg| reg.url == ALIAS_PAGE.url));
        assert!(registrations.iter().copied().all(archetype_sensitive));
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

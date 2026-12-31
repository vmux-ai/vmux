use std::collections::HashMap;

use bevy_app::{App, Plugin, PreStartup};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::{Command, Commands, Component, Entity, World};
use bevy_ecs::world::DeferredWorld;
use dioxus::core::{Element, VirtualDom};

use crate::hooks::UiStateSnapshots;
use crate::transport::HostBinding;

use super::Renderer;

pub type PageComponent = fn() -> Element;

#[derive(Clone)]
pub struct PageMountConfig {
    pub component: PageComponent,
    pub renderer: Renderer,
    pub snapshots: UiStateSnapshots,
    pub host: Option<HostBinding>,
}

impl
    From<(
        PageComponent,
        Renderer,
        UiStateSnapshots,
        Option<HostBinding>,
    )> for PageMountConfig
{
    fn from(
        (component, renderer, snapshots, host): (
            PageComponent,
            Renderer,
            UiStateSnapshots,
            Option<HostBinding>,
        ),
    ) -> Self {
        Self {
            component,
            renderer,
            snapshots,
            host,
        }
    }
}

impl From<PageMountConfig> for VirtualDom {
    fn from(config: PageMountConfig) -> Self {
        let dom = Self::new(config.component);
        dom.provide_root_context(config.renderer);
        dom.provide_root_context(config.snapshots);
        if let Some(host) = config.host {
            dom.provide_root_context(host);
        }
        dom
    }
}

#[derive(Default)]
pub struct PageComponentCatalog {
    pub registered: Vec<PageComponent>,
    pub mounted: HashMap<Entity, PageComponent>,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageRegistration {
    pub url: &'static str,
    pub title: &'static str,
    pub owns_subtree: bool,
    pub slot: usize,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageMount {
    pub renderer: Renderer,
    pub mounted: bool,
}

#[derive(Component)]
#[component(on_add = on_add::<F>)]
pub struct PageMountTarget<F: Into<PageComponent> + Copy + Send + Sync + 'static>(pub F);

fn on_add<F: Into<PageComponent> + Copy + Send + Sync + 'static>(
    mut world: DeferredWorld,
    context: HookContext,
) {
    let Some(component) = world
        .get::<PageMountTarget<F>>(context.entity)
        .map(|target| target.0.into())
    else {
        return;
    };
    let entity = context.entity;
    world
        .commands()
        .queue(RegisterPageMount { entity, component });
    world
        .commands()
        .entity(entity)
        .try_remove::<PageMountTarget<F>>();
}

struct RegisterPageMount {
    entity: Entity,
    component: PageComponent,
}

impl Command for RegisterPageMount {
    type Out = ();

    fn apply(self, world: &mut World) {
        if !world.contains_non_send::<PageComponentCatalog>() {
            world.init_non_send::<PageComponentCatalog>();
        }
        world
            .non_send_mut::<PageComponentCatalog>()
            .mounted
            .insert(self.entity, self.component);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct UiPagePlugin {
    url: &'static str,
    title: &'static str,
    owns_subtree: bool,
    component: PageComponent,
}

impl UiPagePlugin {
    pub const fn page(url: &'static str, title: &'static str, component: PageComponent) -> Self {
        Self {
            url,
            title,
            owns_subtree: false,
            component,
        }
    }

    pub const fn subtree(url: &'static str, title: &'static str, component: PageComponent) -> Self {
        Self {
            url,
            title,
            owns_subtree: true,
            component,
        }
    }
}

impl Plugin for UiPagePlugin {
    fn build(&self, app: &mut App) {
        app.init_non_send::<PageComponentCatalog>();
        let slot = {
            let mut catalog = app.world_mut().non_send_mut::<PageComponentCatalog>();
            let slot = catalog.registered.len();
            catalog.registered.push(self.component);
            slot
        };
        let registration = PageRegistration {
            url: self.url,
            title: self.title,
            owns_subtree: self.owns_subtree,
            slot,
        };
        app.add_systems(PreStartup, move |mut commands: Commands| {
            commands.spawn(registration);
        });
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use dioxus::core::ScopeId;
    use dioxus::prelude::*;

    use super::*;
    use crate::surface::use_renderer;

    #[component]
    fn EmptyPage() -> Element {
        VNode::empty()
    }

    #[test]
    fn page_mount_config_provisions_renderer_snapshots_and_host_contexts() {
        let html_dom = VirtualDom::from(PageMountConfig {
            component: EmptyPage,
            renderer: Renderer::Html,
            snapshots: UiStateSnapshots::default(),
            host: Some(HostBinding::default()),
        });
        assert_eq!(
            html_dom.runtime().in_scope(ScopeId::ROOT, use_renderer),
            Renderer::Html
        );
        assert!(
            html_dom
                .runtime()
                .in_scope(ScopeId::ROOT, || HostBinding::try_from(()).ok())
                .is_some()
        );

        let tui_dom = VirtualDom::from(PageMountConfig {
            component: EmptyPage,
            renderer: Renderer::Tui,
            snapshots: UiStateSnapshots::default(),
            host: None,
        });
        assert_eq!(
            tui_dom.runtime().in_scope(ScopeId::ROOT, use_renderer),
            Renderer::Tui
        );
        assert!(
            tui_dom
                .runtime()
                .in_scope(ScopeId::ROOT, || HostBinding::try_from(()).ok())
                .is_none()
        );
    }

    #[test]
    fn ui_page_plugin_spawns_exact_and_subtree_registrations() {
        let mut app = App::new();
        app.add_plugins((
            UiPagePlugin::page("app://demo/", "Demo", EmptyPage),
            UiPagePlugin::subtree("app://docs/", "Docs", EmptyPage),
        ));
        app.update();

        let world = app.world_mut();
        let registrations: Vec<PageRegistration> = world
            .query::<&PageRegistration>()
            .iter(world)
            .copied()
            .collect();
        assert_eq!(registrations.len(), 2);
        assert!(
            registrations
                .iter()
                .any(|reg| reg.url == "app://demo/" && !reg.owns_subtree && reg.title == "Demo")
        );
        assert!(
            registrations
                .iter()
                .any(|reg| reg.url == "app://docs/" && reg.owns_subtree && reg.title == "Docs")
        );
        assert_eq!(world.non_send::<PageComponentCatalog>().registered.len(), 2);
    }
}

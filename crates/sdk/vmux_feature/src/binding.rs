use std::marker::PhantomData;
#[cfg(all(not(target_os = "ios"), feature = "page-binding"))]
use vmux_ecs::page::PageManifest;

use crate::manifest::{FeatureId, FeatureManifest, FeatureManifestSource, Page};
use crate::page_binding::ResolvedPage;

pub struct FeaturePageBinding<M> {
    selector: Option<&'static str>,
    owner: PhantomData<fn() -> M>,
}

impl<M: FeatureManifestSource> FeaturePageBinding<M> {
    pub const fn new(selector: Option<&'static str>) -> Self {
        Self {
            selector,
            owner: PhantomData,
        }
    }

    pub fn declaration(&self) -> Result<&'static Page, String> {
        let manifest = M::manifest();
        let Some(selector) = self.selector else {
            return manifest
                .pages
                .first()
                .ok_or_else(|| format!("feature {} has no pages", std::any::type_name::<M>()));
        };
        let mut selected = None;
        for page in &manifest.pages {
            if page.name != selector {
                continue;
            }
            if selected.is_some() {
                return Err(format!(
                    "feature {} contains duplicate page {selector}",
                    std::any::type_name::<M>()
                ));
            }
            selected = Some(page);
        }
        selected.ok_or_else(|| {
            format!(
                "feature {} has no page named {selector}",
                std::any::type_name::<M>()
            )
        })
    }

    pub fn validate(&self, states: &[&str]) -> Result<(), String> {
        let page = self.declaration()?;
        for state in states {
            if !page
                .permissions
                .iter()
                .any(|permission| permission == state)
            {
                return Err(format!(
                    "page {} does not permit subscribed UI state {state}",
                    page.url
                ));
            }
        }
        Ok(())
    }

    pub fn permissions(&self) -> Result<&'static [&'static str], String> {
        Ok(ResolvedPage::for_declaration::<M>(self.declaration()?).permissions)
    }

    #[cfg(feature = "page-binding")]
    pub fn page(
        &self,
        mut page: vmux_page::Page,
        states: &[&str],
    ) -> Result<vmux_page::Page, String> {
        self.validate(states)?;
        let resolved = ResolvedPage::for_declaration::<M>(self.declaration()?);
        let declaration = resolved.declaration;
        page.url = &declaration.url;
        page.title = &declaration.title;
        page.permissions = resolved.permissions;
        page.owns_subtree |= declaration.owns_subtree;
        if page.document_url.is_none() && !declaration.manifest_url.is_empty() {
            page.document_url = Some(&declaration.manifest_url);
        }
        Ok(page)
    }

    #[cfg(all(not(target_os = "ios"), feature = "page-binding"))]
    pub fn manifest(&self) -> Result<&'static PageManifest, String> {
        ResolvedPage::for_declaration::<M>(self.declaration()?).manifest()
    }
}

#[derive(Clone, Copy)]
pub struct PageBindingRegistration {
    owner: fn() -> FeatureId,
    declaration: fn() -> &'static FeatureManifest,
    type_name: fn() -> &'static str,
    validate: fn(&FeatureManifest, &Self) -> Result<(), String>,
    selector: Option<&'static str>,
    states: &'static [&'static str],
}

impl PageBindingRegistration {
    pub const fn of<M: FeatureManifestSource>(
        selector: Option<&'static str>,
        states: &'static [&'static str],
    ) -> Self {
        Self {
            owner: FeatureId::of::<M>,
            declaration: M::manifest,
            type_name: std::any::type_name::<M>,
            validate: Self::validate::<M>,
            selector,
            states,
        }
    }

    fn validate<M: FeatureManifestSource>(
        manifest: &FeatureManifest,
        registration: &Self,
    ) -> Result<(), String> {
        if manifest.pages != M::manifest().pages {
            return Err("accepted page declarations differ from cached Rust bindings".into());
        }
        FeaturePageBinding::<M>::new(registration.selector).validate(registration.states)
    }

    pub fn validate_owner(
        &self,
        owner: FeatureId,
        manifest: &FeatureManifest,
    ) -> Result<(), String> {
        if (self.owner)() != owner {
            return Ok(());
        }
        (self.validate)(manifest, self)
    }
}

#[derive(Clone, Copy)]
pub struct CommandBindingRegistration {
    owner: fn() -> FeatureId,
    declaration: fn() -> &'static FeatureManifest,
    selector: Option<&'static str>,
}

impl CommandBindingRegistration {
    pub fn owner(&self) -> FeatureId {
        (self.owner)()
    }

    pub const fn of<M: FeatureManifestSource>(selector: Option<&'static str>) -> Self {
        Self {
            owner: FeatureId::of::<M>,
            declaration: M::manifest,
            selector,
        }
    }

    pub fn declaration(&self) -> &'static FeatureManifest {
        (self.declaration)()
    }

    pub fn validate(&self) -> Result<(), String> {
        let Some(selector) = self.selector else {
            return Ok(());
        };
        let mut matches = 0;
        for command in &self.declaration().commands {
            if command.id == selector {
                matches += 1;
            }
        }
        if matches != 1 {
            return Err(format!(
                "feature must declare command {selector} exactly once"
            ));
        }
        Ok(())
    }

    pub fn validate_owner(
        &self,
        owner: FeatureId,
        manifest: &FeatureManifest,
    ) -> Result<(), String> {
        if (self.owner)() != owner {
            return Ok(());
        }
        if manifest.commands != self.declaration().commands {
            return Err("accepted command declarations differ from cached Rust bindings".into());
        }
        self.validate()
    }
}

pub trait FeatureCommandBinding {
    const REGISTRATION: CommandBindingRegistration;
}

#[cfg(feature = "ecs")]
#[derive(bevy_ecs::prelude::Component, Clone, Copy)]
pub struct RegisteredPageBinding {
    pub(crate) owner: FeatureId,
    pub(crate) manifest: &'static FeatureManifest,
    pub(crate) type_name: &'static str,
    pub(crate) selector: Option<&'static str>,
    pub(crate) states: &'static [&'static str],
}

#[cfg(feature = "ecs")]
#[derive(bevy_ecs::prelude::Component, Clone, Copy)]
pub struct RegisteredCommandBinding {
    pub(crate) owner: FeatureId,
    pub(crate) manifest: &'static FeatureManifest,
    pub(crate) selector: Option<&'static str>,
}

#[cfg(feature = "ecs")]
pub trait FeatureBindingAppExt {
    fn register_page_binding(&mut self, registration: PageBindingRegistration) -> &mut Self;
    fn register_page_bindings(&mut self, registrations: &[PageBindingRegistration]) -> &mut Self;
    fn register_command_binding(&mut self, registration: CommandBindingRegistration) -> &mut Self;
    fn register_feature_command_binding<T: FeatureCommandBinding>(&mut self) -> &mut Self;
}

#[cfg(feature = "ecs")]
impl FeatureBindingAppExt for bevy_app::App {
    fn register_page_binding(&mut self, registration: PageBindingRegistration) -> &mut Self {
        let materialized = RegisteredPageBinding {
            owner: (registration.owner)(),
            manifest: (registration.declaration)(),
            type_name: (registration.type_name)(),
            selector: registration.selector,
            states: registration.states,
        };
        let already_registered = self
            .world_mut()
            .query::<&RegisteredPageBinding>()
            .iter(self.world())
            .any(|entry| {
                entry.owner == materialized.owner
                    && entry.selector == materialized.selector
                    && entry.states == materialized.states
            });
        if !already_registered {
            self.world_mut().spawn(materialized);
        }
        self
    }

    fn register_page_bindings(&mut self, registrations: &[PageBindingRegistration]) -> &mut Self {
        for registration in registrations {
            self.register_page_binding(*registration);
        }
        self
    }

    fn register_command_binding(&mut self, registration: CommandBindingRegistration) -> &mut Self {
        let materialized = RegisteredCommandBinding {
            owner: (registration.owner)(),
            manifest: (registration.declaration)(),
            selector: registration.selector,
        };
        let already_registered = self
            .world_mut()
            .query::<&RegisteredCommandBinding>()
            .iter(self.world())
            .any(|entry| {
                entry.owner == materialized.owner && entry.selector == materialized.selector
            });
        if !already_registered {
            self.world_mut().spawn(materialized);
        }
        self
    }

    fn register_feature_command_binding<T: FeatureCommandBinding>(&mut self) -> &mut Self {
        self.register_command_binding(T::REGISTRATION)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Feature;
    struct Ambiguous;

    impl FeatureManifestSource for Feature {
        const SOURCE: &'static str = r#"(pages: [
            (name: "main", url: "vmux://example/", title: "Example", permissions: ["Allowed"]),
            (name: "detail", url: "vmux://example/detail", title: "Detail", permissions: ["Detail"]),
        ])"#;

        fn cache() -> &'static std::sync::OnceLock<FeatureManifest> {
            static CACHE: std::sync::OnceLock<FeatureManifest> = std::sync::OnceLock::new();
            &CACHE
        }
    }

    impl FeatureManifestSource for Ambiguous {
        const SOURCE: &'static str = r#"(pages: [
            (name: "main", url: "vmux://one/", title: "One"),
            (name: "main", url: "vmux://two/", title: "Two"),
        ])"#;

        fn cache() -> &'static std::sync::OnceLock<FeatureManifest> {
            static CACHE: std::sync::OnceLock<FeatureManifest> = std::sync::OnceLock::new();
            &CACHE
        }
    }

    #[test]
    fn selectors_share_cached_declarations_and_refuse_missing_ambiguous_or_unpermitted_bindings() {
        let binding = FeaturePageBinding::<Feature>::new(Some("detail"));
        binding.validate(&["Detail"]).unwrap();
        assert!(std::ptr::eq(
            binding.declaration().unwrap(),
            &Feature::manifest().pages[1]
        ));
        assert!(binding.validate(&["Allowed"]).is_err());
        assert!(
            FeaturePageBinding::<Feature>::new(Some("missing"))
                .declaration()
                .is_err()
        );
        assert!(
            FeaturePageBinding::<Ambiguous>::new(Some("main"))
                .declaration()
                .is_err()
        );
    }
}

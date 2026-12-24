use std::fmt;
use std::marker::PhantomData;
#[cfg(all(not(target_os = "ios"), feature = "page-binding"))]
use vmux_ecs::page::PageManifest;

use crate::manifest::{FeatureId, FeatureManifest, FeatureManifestSource, Page};
use crate::page_binding::ResolvedPage;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BindingError {
    NoPages {
        feature: &'static str,
    },
    DuplicatePage {
        feature: &'static str,
        selector: &'static str,
    },
    MissingPage {
        feature: &'static str,
        selector: &'static str,
    },
    UnpermittedUiState {
        page_url: String,
        state: String,
    },
    StalePageBindings,
    InvalidCommandCount {
        selector: &'static str,
    },
    StaleCommandBindings,
    InvalidPageManifest(String),
}

impl fmt::Display for BindingError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoPages { feature } => write!(formatter, "feature {feature} has no pages"),
            Self::DuplicatePage { feature, selector } => {
                write!(
                    formatter,
                    "feature {feature} contains duplicate page {selector}"
                )
            }
            Self::MissingPage { feature, selector } => {
                write!(formatter, "feature {feature} has no page named {selector}")
            }
            Self::UnpermittedUiState { page_url, state } => write!(
                formatter,
                "page {page_url} does not permit subscribed UI state {state}"
            ),
            Self::StalePageBindings => {
                formatter.write_str("accepted page declarations differ from cached Rust bindings")
            }
            Self::InvalidCommandCount { selector } => {
                write!(
                    formatter,
                    "feature must declare command {selector} exactly once"
                )
            }
            Self::StaleCommandBindings => formatter
                .write_str("accepted command declarations differ from cached Rust bindings"),
            Self::InvalidPageManifest(detail) => formatter.write_str(detail),
        }
    }
}

impl std::error::Error for BindingError {}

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

    pub fn declaration(&self) -> Result<&'static Page, BindingError> {
        let manifest = M::manifest();
        let Some(selector) = self.selector else {
            return manifest.pages.first().ok_or(BindingError::NoPages {
                feature: std::any::type_name::<M>(),
            });
        };
        let mut selected = None;
        for page in &manifest.pages {
            if page.name != selector {
                continue;
            }
            if selected.is_some() {
                return Err(BindingError::DuplicatePage {
                    feature: std::any::type_name::<M>(),
                    selector,
                });
            }
            selected = Some(page);
        }
        selected.ok_or(BindingError::MissingPage {
            feature: std::any::type_name::<M>(),
            selector,
        })
    }

    pub fn validate(&self, states: &[&str]) -> Result<(), BindingError> {
        let page = self.declaration()?;
        for state in states {
            if !page
                .permissions
                .iter()
                .any(|permission| permission == state)
            {
                return Err(BindingError::UnpermittedUiState {
                    page_url: page.url.clone(),
                    state: (*state).to_string(),
                });
            }
        }
        Ok(())
    }

    pub fn permissions(&self) -> Result<&'static [&'static str], BindingError> {
        Ok(ResolvedPage::for_declaration::<M>(self.declaration()?).permissions)
    }

    #[cfg(feature = "page-binding")]
    pub fn page(
        &self,
        mut page: vmux_page::Page,
        states: &[&str],
    ) -> Result<vmux_page::Page, BindingError> {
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
    pub fn manifest(&self) -> Result<&'static PageManifest, BindingError> {
        ResolvedPage::for_declaration::<M>(self.declaration()?).manifest()
    }
}

#[derive(Clone, Copy)]
pub struct PageBindingRegistration {
    owner: fn() -> FeatureId,
    #[cfg(feature = "ecs")]
    declaration: fn() -> &'static FeatureManifest,
    #[cfg(feature = "ecs")]
    type_name: fn() -> &'static str,
    validate: fn(&FeatureManifest, &Self) -> Result<(), BindingError>,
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
            #[cfg(feature = "ecs")]
            declaration: M::manifest,
            #[cfg(feature = "ecs")]
            type_name: std::any::type_name::<M>,
            validate: Self::validate::<M>,
            selector,
            states,
        }
    }

    fn validate<M: FeatureManifestSource>(
        manifest: &FeatureManifest,
        registration: &Self,
    ) -> Result<(), BindingError> {
        if manifest.pages != M::manifest().pages {
            return Err(BindingError::StalePageBindings);
        }
        FeaturePageBinding::<M>::new(registration.selector).validate(registration.states)
    }

    pub fn validate_owner(
        &self,
        owner: FeatureId,
        manifest: &FeatureManifest,
    ) -> Result<(), BindingError> {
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

    pub fn validate(&self) -> Result<(), BindingError> {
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
            return Err(BindingError::InvalidCommandCount { selector });
        }
        Ok(())
    }

    pub fn validate_owner(
        &self,
        owner: FeatureId,
        manifest: &FeatureManifest,
    ) -> Result<(), BindingError> {
        if (self.owner)() != owner {
            return Ok(());
        }
        if manifest.commands != self.declaration().commands {
            return Err(BindingError::StaleCommandBindings);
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

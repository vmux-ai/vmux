use std::fmt;
use std::sync::OnceLock;
#[cfg(all(not(target_os = "ios"), feature = "page-binding"))]
use vmux_ecs::page::PageManifest;

use crate::manifest::{FeatureDeclaration, FeatureId, FeatureManifest, Page};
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
    declaration: FeatureDeclaration<M>,
    selector: Option<&'static str>,
}

impl<M: 'static> FeaturePageBinding<M> {
    pub const fn new(declaration: FeatureDeclaration<M>, selector: Option<&'static str>) -> Self {
        Self {
            declaration,
            selector,
        }
    }

    pub fn declaration(&self) -> Result<&'static Page, BindingError> {
        let manifest = self.declaration.manifest();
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
    source: &'static str,
    cache: fn() -> &'static OnceLock<FeatureManifest>,
    type_name: fn() -> &'static str,
    selector: Option<&'static str>,
    states: &'static [&'static str],
}

impl PageBindingRegistration {
    pub const fn of<M: 'static>(
        declaration: FeatureDeclaration<M>,
        selector: Option<&'static str>,
        states: &'static [&'static str],
    ) -> Self {
        Self {
            owner: FeatureId::of::<M>,
            source: declaration.source,
            cache: declaration.cache,
            type_name: std::any::type_name::<M>,
            selector,
            states,
        }
    }

    pub fn declaration(&self) -> &'static FeatureManifest {
        (self.cache)().get_or_init(|| FeatureManifest::parse(self.source))
    }

    pub fn validate_owner(
        &self,
        owner: FeatureId,
        manifest: &FeatureManifest,
    ) -> Result<(), BindingError> {
        if (self.owner)() != owner {
            return Ok(());
        }
        let cached = self.declaration();
        if manifest.pages != cached.pages {
            return Err(BindingError::StalePageBindings);
        }
        let page = match self.selector {
            None => cached.pages.first().ok_or(BindingError::NoPages {
                feature: (self.type_name)(),
            })?,
            Some(selector) => {
                let mut selected = None;
                for page in &cached.pages {
                    if page.name != selector {
                        continue;
                    }
                    if selected.is_some() {
                        return Err(BindingError::DuplicatePage {
                            feature: (self.type_name)(),
                            selector,
                        });
                    }
                    selected = Some(page);
                }
                selected.ok_or(BindingError::MissingPage {
                    feature: (self.type_name)(),
                    selector,
                })?
            }
        };
        for state in self.states {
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
}

#[derive(Clone, Copy)]
pub struct CommandBindingRegistration {
    owner: fn() -> FeatureId,
    source: &'static str,
    cache: fn() -> &'static OnceLock<FeatureManifest>,
    selector: Option<&'static str>,
}

impl CommandBindingRegistration {
    pub fn owner(&self) -> FeatureId {
        (self.owner)()
    }

    pub const fn of<M: 'static>(
        declaration: FeatureDeclaration<M>,
        selector: Option<&'static str>,
    ) -> Self {
        Self {
            owner: FeatureId::of::<M>,
            source: declaration.source,
            cache: declaration.cache,
            selector,
        }
    }

    pub fn declaration(&self) -> &'static FeatureManifest {
        (self.cache)().get_or_init(|| FeatureManifest::parse(self.source))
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
pub struct FeatureBindingPlugin {
    pages: Vec<PageBindingRegistration>,
    commands: Vec<CommandBindingRegistration>,
}

#[cfg(feature = "ecs")]
impl FeatureBindingPlugin {
    pub fn page(registration: PageBindingRegistration) -> Self {
        Self {
            pages: vec![registration],
            commands: Vec::new(),
        }
    }

    pub fn pages(registrations: &[PageBindingRegistration]) -> Self {
        Self {
            pages: registrations.to_vec(),
            commands: Vec::new(),
        }
    }

    pub fn command(registration: CommandBindingRegistration) -> Self {
        Self {
            pages: Vec::new(),
            commands: vec![registration],
        }
    }
}

#[cfg(feature = "ecs")]
impl bevy_app::Plugin for FeatureBindingPlugin {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut bevy_app::App) {
        for registration in &self.pages {
            let materialized = RegisteredPageBinding {
                owner: (registration.owner)(),
                manifest: registration.declaration(),
                type_name: (registration.type_name)(),
                selector: registration.selector,
                states: registration.states,
            };
            let already_registered = app
                .world_mut()
                .query::<&RegisteredPageBinding>()
                .iter(app.world())
                .any(|entry| {
                    entry.owner == materialized.owner
                        && entry.selector == materialized.selector
                        && entry.states == materialized.states
                });
            if !already_registered {
                app.world_mut().spawn(materialized);
            }
        }
        for registration in &self.commands {
            let materialized = RegisteredCommandBinding {
                owner: (registration.owner)(),
                manifest: registration.declaration(),
                selector: registration.selector,
            };
            let already_registered = app
                .world_mut()
                .query::<&RegisteredCommandBinding>()
                .iter(app.world())
                .any(|entry| {
                    entry.owner == materialized.owner && entry.selector == materialized.selector
                });
            if !already_registered {
                app.world_mut().spawn(materialized);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Feature;
    struct Ambiguous;

    impl Feature {
        const MANIFEST: FeatureDeclaration<Self> = FeatureDeclaration::new(
            r#"(pages: [
                (name: "main", url: "vmux://example/", title: "Example", permissions: ["Allowed"]),
                (name: "detail", url: "vmux://example/detail", title: "Detail", permissions: ["Detail"]),
            ])"#,
            || {
                static CACHE: OnceLock<FeatureManifest> = OnceLock::new();
                &CACHE
            },
        );
    }

    impl Ambiguous {
        const MANIFEST: FeatureDeclaration<Self> = FeatureDeclaration::new(
            r#"(pages: [
                (name: "main", url: "vmux://one/", title: "One"),
                (name: "main", url: "vmux://two/", title: "Two"),
            ])"#,
            || {
                static CACHE: OnceLock<FeatureManifest> = OnceLock::new();
                &CACHE
            },
        );
    }

    #[test]
    fn selectors_share_cached_declarations_and_refuse_missing_ambiguous_or_unpermitted_bindings() {
        let binding = FeaturePageBinding::new(Feature::MANIFEST, Some("detail"));
        binding.validate(&["Detail"]).unwrap();
        assert!(std::ptr::eq(
            binding.declaration().unwrap(),
            &Feature::MANIFEST.manifest().pages[1]
        ));
        assert!(binding.validate(&["Allowed"]).is_err());
        assert!(
            FeaturePageBinding::new(Feature::MANIFEST, Some("missing"))
                .declaration()
                .is_err()
        );
        assert!(
            FeaturePageBinding::new(Ambiguous::MANIFEST, Some("main"))
                .declaration()
                .is_err()
        );
    }
}

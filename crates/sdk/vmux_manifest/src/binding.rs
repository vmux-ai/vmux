use std::any::{TypeId, type_name};
use std::error::Error;
use std::fmt;
use std::sync::OnceLock;
#[cfg(all(not(target_os = "ios"), feature = "page-binding"))]
use vmux_ecs::page::PageManifest;

use crate::manifest::{FeatureDeclaration, FeatureId, FeatureManifest, Page};
use crate::page_binding::ResolvedPageRef;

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

impl Error for BindingError {}

pub struct PageBinding<M> {
    pub declaration: FeatureDeclaration<M>,
    pub selector: Option<&'static str>,
}

impl<M> From<(FeatureDeclaration<M>, Option<&'static str>)> for PageBinding<M> {
    fn from((declaration, selector): (FeatureDeclaration<M>, Option<&'static str>)) -> Self {
        Self {
            declaration,
            selector,
        }
    }
}

impl<M: 'static> TryFrom<&PageBinding<M>> for &'static Page {
    type Error = BindingError;

    fn try_from(binding: &PageBinding<M>) -> Result<Self, Self::Error> {
        let manifest = <&FeatureManifest>::from(binding.declaration);
        let Some(selector) = binding.selector else {
            return manifest.pages.first().ok_or(BindingError::NoPages {
                feature: type_name::<M>(),
            });
        };
        let mut selected = None;
        for page in &manifest.pages {
            if page.name != selector {
                continue;
            }
            if selected.is_some() {
                return Err(BindingError::DuplicatePage {
                    feature: type_name::<M>(),
                    selector,
                });
            }
            selected = Some(page);
        }
        selected.ok_or(BindingError::MissingPage {
            feature: type_name::<M>(),
            selector,
        })
    }
}

pub struct ValidPageBinding;

impl<M: 'static> TryFrom<(&PageBinding<M>, &[&str])> for ValidPageBinding {
    type Error = BindingError;

    fn try_from((binding, states): (&PageBinding<M>, &[&str])) -> Result<Self, Self::Error> {
        let page = <&'static Page>::try_from(binding)?;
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
        Ok(Self)
    }
}

impl<M: 'static> TryFrom<&PageBinding<M>> for &'static [&'static str] {
    type Error = BindingError;

    fn try_from(binding: &PageBinding<M>) -> Result<Self, Self::Error> {
        Ok(
            ResolvedPageRef::from((TypeId::of::<M>(), <&'static Page>::try_from(binding)?))
                .0
                .permissions,
        )
    }
}

#[cfg(all(not(target_os = "ios"), feature = "page-binding"))]
impl<M: 'static> TryFrom<&PageBinding<M>> for &'static PageManifest {
    type Error = BindingError;

    fn try_from(binding: &PageBinding<M>) -> Result<Self, Self::Error> {
        let resolved =
            ResolvedPageRef::from((TypeId::of::<M>(), <&'static Page>::try_from(binding)?)).0;
        match resolved
            .host
            .get_or_init(|| PageManifest::try_from(resolved))
        {
            Ok(manifest) => Ok(manifest),
            Err(error) => Err(error.clone()),
        }
    }
}

#[derive(Clone, Copy)]
pub struct PageBindingRegistration {
    pub owner: fn() -> FeatureId,
    pub source: &'static str,
    pub cache: fn() -> &'static OnceLock<FeatureManifest>,
    pub type_name: fn() -> &'static str,
    pub selector: Option<&'static str>,
    pub states: &'static [&'static str],
}

#[derive(Clone, Copy)]
pub struct CommandBindingRegistration {
    pub owner: fn() -> FeatureId,
    pub source: &'static str,
    pub cache: fn() -> &'static OnceLock<FeatureManifest>,
    pub selector: Option<&'static str>,
}

#[cfg(feature = "command")]
pub(crate) struct ValidCommandBinding;

#[cfg(feature = "command")]
impl TryFrom<&CommandBindingRegistration> for ValidCommandBinding {
    type Error = BindingError;

    fn try_from(registration: &CommandBindingRegistration) -> Result<Self, Self::Error> {
        let Some(selector) = registration.selector else {
            return Ok(Self);
        };
        let manifest = (registration.cache)().get_or_init(|| {
            FeatureManifest::try_from(registration.source)
                .unwrap_or_else(|error| panic!("invalid embedded feature manifest: {error}"))
        });
        let mut matches = 0;
        for command in &manifest.commands {
            if command.id == selector {
                matches += 1;
            }
        }
        if matches != 1 {
            return Err(BindingError::InvalidCommandCount { selector });
        }
        Ok(Self)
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
pub struct BindingPlugin {
    pages: Vec<PageBindingRegistration>,
    commands: Vec<CommandBindingRegistration>,
}

#[cfg(feature = "ecs")]
impl BindingPlugin {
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
impl bevy_app::Plugin for BindingPlugin {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut bevy_app::App) {
        for registration in &self.pages {
            let materialized = RegisteredPageBinding {
                owner: (registration.owner)(),
                manifest: (registration.cache)().get_or_init(|| {
                    FeatureManifest::try_from(registration.source).unwrap_or_else(|error| {
                        panic!("invalid embedded feature manifest: {error}")
                    })
                }),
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
                manifest: (registration.cache)().get_or_init(|| {
                    FeatureManifest::try_from(registration.source).unwrap_or_else(|error| {
                        panic!("invalid embedded feature manifest: {error}")
                    })
                }),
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
    use std::marker::PhantomData;
    use std::ptr;

    use super::*;

    struct Feature;
    struct Ambiguous;

    impl Feature {
        const MANIFEST: FeatureDeclaration<Self> = FeatureDeclaration {
            source: r#"(pages: [
                (name: "main", url: "vmux://example/", title: "Example", permissions: ["Allowed"]),
                (name: "detail", url: "vmux://example/detail", title: "Detail", permissions: ["Detail"]),
            ])"#,
            cache: || {
                static CACHE: OnceLock<FeatureManifest> = OnceLock::new();
                &CACHE
            },
            cli_commands: &[],
            marker: PhantomData,
        };
    }

    impl Ambiguous {
        const MANIFEST: FeatureDeclaration<Self> = FeatureDeclaration {
            source: r#"(pages: [
                (name: "main", url: "vmux://one/", title: "One"),
                (name: "main", url: "vmux://two/", title: "Two"),
            ])"#,
            cache: || {
                static CACHE: OnceLock<FeatureManifest> = OnceLock::new();
                &CACHE
            },
            cli_commands: &[],
            marker: PhantomData,
        };
    }

    #[test]
    fn selectors_share_cached_declarations_and_refuse_missing_ambiguous_or_unpermitted_bindings() {
        let binding = PageBinding {
            declaration: Feature::MANIFEST,
            selector: Some("detail"),
        };
        ValidPageBinding::try_from((&binding, &["Detail"][..])).unwrap();
        assert!(ptr::eq(
            <&'static Page>::try_from(&binding).unwrap(),
            &<&FeatureManifest>::from(Feature::MANIFEST).pages[1]
        ));
        assert!(ValidPageBinding::try_from((&binding, &["Allowed"][..])).is_err());
        assert!(
            <&'static Page>::try_from(&PageBinding {
                declaration: Feature::MANIFEST,
                selector: Some("missing"),
            })
            .is_err()
        );
        assert!(
            <&'static Page>::try_from(&PageBinding {
                declaration: Ambiguous::MANIFEST,
                selector: Some("main"),
            })
            .is_err()
        );
    }
}

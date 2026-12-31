#[crate::contract(Default)]
pub struct PageAddress {
    pub owner: u64,
    pub revision: u64,
    pub url: String,
    pub current: AddressOption,
    pub views: Vec<AddressOption>,
    pub contextual: Vec<AddressOption>,
    pub fixed: Vec<AddressCrumb>,
    pub paths: Vec<AddressCrumb>,
    pub symbols: Vec<AddressCrumb>,
    pub checkout: Option<AddressOption>,
    pub search_active: bool,
    pub search_available: bool,
}

#[crate::contract(Default)]
pub struct AddressCrumb {
    pub entry: AddressOption,
    pub options: Vec<AddressOption>,
    pub tabs: Vec<AddressOption>,
    pub selected_tab: Option<AddressIntent>,
    pub on_open: Option<AddressIntent>,
    pub on_more: Option<AddressIntent>,
    pub pending: bool,
    pub active: bool,
}

#[crate::contract(Default)]
pub struct AddressOption {
    pub label: String,
    pub label_key: String,
    pub title: String,
    pub identity: String,
    pub icon: Option<crate::BuiltinIcon>,
    pub icon_url: String,
    pub path: String,
    pub is_dir: bool,
    pub intent: Option<AddressIntent>,
}

#[crate::contract]
pub enum AddressIntent {
    Navigate {
        url: String,
    },
    Session {
        id: String,
    },
    SessionLocation {
        value: String,
    },
    Section {
        id: String,
    },
    GitBranch {
        reference: String,
    },
    GitCommit {
        commit: String,
    },
    GitCatalogNext {
        catalog: crate::git::GitCatalog,
    },
    File {
        path: String,
    },
    Preview {
        path: String,
        repository: String,
        checkout: String,
    },
    Branches,
    Siblings {
        path: String,
    },
    Goto {
        line: u32,
    },
    Search,
    Checkout {
        repository: String,
        branch: String,
        checkout: String,
    },
    TerminalDirectory {
        path: String,
    },
    TerminalDirectories {
        path: String,
    },
}

#[crate::ui_event]
pub struct PageAddressRequest {
    pub owner: u64,
    pub revision: u64,
    pub url: String,
    pub intent: AddressIntent,
}

#[crate::ui_event]
pub struct PageAddressPublish {
    pub address: PageAddress,
}

#[crate::contract]
pub struct AddressEffect {
    pub revision: u64,
    pub owner: u64,
    pub url: String,
    pub address_revision: u64,
    pub intent: AddressIntent,
}

#[derive(Clone, Copy, Debug)]
pub struct AddressEffectMatch<'a>(pub &'a AddressEffect, pub &'a PageAddress);

impl From<AddressEffectMatch<'_>> for bool {
    fn from(input: AddressEffectMatch<'_>) -> Self {
        let AddressEffectMatch(effect, address) = input;
        effect.owner == address.owner
            && effect.url == address.url
            && effect.address_revision == address.revision
    }
}

impl<'a> From<&'a PageAddress> for &'a str {
    fn from(address: &'a PageAddress) -> Self {
        address.url.split('#').next().unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PageAddressAcceptance<'a>(pub &'a PageAddress, pub &'a PageAddressRequest);

impl From<PageAddressAcceptance<'_>> for bool {
    fn from(input: PageAddressAcceptance<'_>) -> Self {
        let PageAddressAcceptance(address, request) = input;
        address.owner == request.owner
            && address.revision == request.revision
            && address.url == request.url
    }
}

impl TryFrom<(&PageAddress, &str)> for PageAddress {
    type Error = ();

    fn try_from((address, url): (&PageAddress, &str)) -> Result<Self, Self::Error> {
        let mut next = address.clone();
        let mut selected = false;
        for crumbs in [&mut next.fixed, &mut next.paths, &mut next.symbols] {
            for crumb in crumbs {
                for option in &crumb.options {
                    if matches!(&option.intent, Some(AddressIntent::Navigate { url: target }) if target == url)
                    {
                        crumb.entry = option.clone();
                        selected = true;
                        break;
                    }
                }
            }
        }
        if !selected {
            return Err(());
        }
        next.url = url.to_string();
        next.revision = next.revision.saturating_add(1);
        Ok(next)
    }
}

#[crate::ui_state_patch(Default)]
pub struct PageAddressUiStatePatch {
    pub address: Option<PageAddress>,
    pub effect: Option<AddressEffect>,
}

#[crate::ui_state(Default, patch = PageAddressUiStatePatch, version = 4)]
pub struct PageAddressUiState {
    pub address: Option<PageAddress>,
    pub effect: Option<AddressEffect>,
}

impl crate::UiStateProjection<PageAddressUiStatePatch> for PageAddressUiState {
    fn apply(&mut self, patch: PageAddressUiStatePatch) {
        if let Some(address) = patch.address {
            if self
                .effect
                .as_ref()
                .is_some_and(|effect| !bool::from(AddressEffectMatch(effect, &address)))
            {
                self.effect = None;
            }
            self.address = Some(address);
        }
        if let Some(effect) = patch.effect {
            self.effect = Some(effect);
        }
    }

    fn retain(&mut self) {
        self.effect = None;
    }
}

impl From<(String, String, bool)> for AddressOption {
    fn from((label, path, is_dir): (String, String, bool)) -> Self {
        Self {
            label,
            title: path.clone(),
            path: path.clone(),
            is_dir,
            intent: Some(AddressIntent::File { path }),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{UiState, UiStateProjection};

    #[test]
    fn navigation_effects_are_not_replayed_after_reload_or_address_replacement() {
        let address = PageAddress {
            owner: 7,
            revision: 3,
            url: "vmux://settings/".into(),
            ..Default::default()
        };
        let effect = AddressEffect {
            revision: 1,
            owner: address.owner,
            url: address.url.clone(),
            address_revision: address.revision,
            intent: AddressIntent::Section {
                id: "appearance".into(),
            },
        };
        let mut state = PageAddressUiState::from_updates(
            None,
            vec![PageAddressUiStatePatch {
                address: Some(address.clone()),
                effect: Some(effect.clone()),
            }],
        );
        assert!(bool::from(AddressEffectMatch(
            state.effect.as_ref().unwrap(),
            &address,
        )));
        assert!(state.retained().unwrap().effect.is_none());
        let mut replacement = address;
        replacement.url = "vmux://settings/#general".into();
        assert!(!bool::from(AddressEffectMatch(&effect, &replacement)));
        state.apply(PageAddressUiStatePatch {
            address: Some(replacement),
            ..Default::default()
        });
        assert!(state.effect.is_none());
    }
}

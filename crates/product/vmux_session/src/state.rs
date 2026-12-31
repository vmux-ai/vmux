use vmux_api::address::{AddressCrumb, AddressIntent, AddressOption, PageAddress};

pub use vmux_contract::session::state::{
    ChatUiState, ChatUiStatePatch, ManagerUiState, Navigation, NavigationProject,
    NavigationSession, PendingProvider, SessionCatalogUiState, SessionCatalogUiStatePatch,
    SessionDetailUiState, SessionScopeUiState,
};

pub(crate) struct SessionDetailAddress<'a> {
    pub(crate) detail: &'a SessionDetailUiState,
    pub(crate) url: String,
}

impl From<SessionDetailAddress<'_>> for PageAddress {
    fn from(SessionDetailAddress { detail, url }: SessionDetailAddress<'_>) -> Self {
        let mut address = PageAddress {
            url,
            current: AddressOption {
                label_key: "sessions-title".into(),
                icon: Some(vmux_api::BuiltinIcon::MessagesRound),
                intent: Some(AddressIntent::Navigate {
                    url: "vmux://sessions/".into(),
                }),
                ..Default::default()
            },
            ..Default::default()
        };
        let Some(session) = &detail.session else {
            return address;
        };
        if let Some(repository) = &detail.repository
            && !repository.url.is_empty()
        {
            address.contextual.push(AddressOption {
                label_key: "git-title".into(),
                icon: Some(vmux_api::BuiltinIcon::GitBranch),
                intent: Some(AddressIntent::Navigate {
                    url: repository.url.clone(),
                }),
                ..Default::default()
            });
        }
        if !session.cwd.is_empty()
            && let Ok(url) = url::Url::from_directory_path(&session.cwd)
        {
            address.contextual.push(AddressOption {
                label_key: "editor-editor".into(),
                icon: Some(vmux_api::BuiltinIcon::Code),
                intent: Some(AddressIntent::Navigate { url: url.into() }),
                ..Default::default()
            });
        }
        let title = vmux_session::SessionSummaryProjection::from((
            session,
            detail.stages.as_slice(),
            vmux_ecs::UnixMillis::now().0,
        ))
        .title;
        let project = detail
            .repository
            .as_ref()
            .map(|repository| repository.project_url.as_str());
        let options = detail
            .navigation
            .sessions
            .iter()
            .filter(|session| project.is_none_or(|project| session.project_url == project))
            .map(|session| AddressOption {
                label: session.title.clone(),
                identity: session.id.clone(),
                intent: Some(AddressIntent::Session {
                    id: session.id.clone(),
                }),
                ..Default::default()
            })
            .collect();
        address.fixed.push(AddressCrumb {
            entry: AddressOption {
                label: title,
                identity: session.id.clone(),
                intent: Some(AddressIntent::Session {
                    id: session.id.clone(),
                }),
                ..Default::default()
            },
            options,
            active: true,
            ..Default::default()
        });
        address
    }
}

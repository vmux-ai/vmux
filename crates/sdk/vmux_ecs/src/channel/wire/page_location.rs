use super::{BinEvent, HostEvent, UiEvent, UiState};

#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub struct PageLocationRequest {
    pub fragment: String,
}

impl BinEvent for PageLocationRequest {
    const ID: &'static str = "page_location@1";
    const NAME: &'static str = "page_location";
    const PERMISSION: &'static str = "PageLocationRequest";
}

impl UiEvent for PageLocationRequest {}

impl TryFrom<&PageLocationRequest> for PageLocationUiState {
    type Error = ();

    fn try_from(request: &PageLocationRequest) -> Result<Self, Self::Error> {
        if request.fragment.len() > 2048
            || request.fragment.contains('#')
            || request.fragment.chars().any(char::is_whitespace)
            || request.fragment.chars().any(char::is_control)
        {
            return Err(());
        }
        Ok(Self {
            fragment: request.fragment.clone(),
        })
    }
}

#[derive(
    Debug,
    Clone,
    Default,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub struct PageLocationUiState {
    pub fragment: String,
}

impl BinEvent for PageLocationUiState {
    const ID: &'static str = "page_location_ui_state@1";
    const NAME: &'static str = "page_location_ui_state";
    const PERMISSION: &'static str = "PageLocationUiState";
}

impl HostEvent for PageLocationUiState {}

impl UiState for PageLocationUiState {
    type Update = Self;

    const AUTO_DIFF: bool = true;

    fn from_updates(_previous: Option<Self>, mut updates: Vec<Self::Update>) -> Self {
        updates.pop().unwrap_or_default()
    }

    fn retain(&mut self) {}

    fn apply_updates(&mut self, mut updates: Vec<Self::Update>) {
        if let Some(state) = updates.pop() {
            *self = state;
        }
    }

    fn diff_from(&self, previous: &Self) -> Option<Self::Update> {
        (self != previous).then(|| self.clone())
    }

    fn diff_updates(&mut self, mut updates: Vec<Self::Update>) -> Option<Self::Update> {
        let next = updates.pop()?;
        if *self == next {
            return None;
        }
        let diff = next.clone();
        *self = next;
        Some(diff)
    }
}

impl From<&str> for PageLocationUiState {
    fn from(url: &str) -> Self {
        Self {
            fragment: url
                .split_once('#')
                .map(|(_, fragment)| fragment)
                .unwrap_or_default()
                .to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageLocationUrl(pub String);

impl From<(&PageLocationUiState, &str)> for PageLocationUrl {
    fn from((state, current): (&PageLocationUiState, &str)) -> Self {
        let base = current.split('#').next().unwrap_or(current);
        if state.fragment.is_empty() {
            return Self(base.to_string());
        }
        Self(format!("{base}#{}", state.fragment))
    }
}

use crate::PageIcon;

#[vmux_api::contract(Copy, Default, Eq)]
pub enum ProviderHealth {
    #[default]
    Unknown,
    Healthy,
    Offline,
}

#[vmux_api::contract(Default, Eq)]
pub struct CommandPaletteAgent {
    pub url: String,
    pub title: String,
    pub icon: PageIcon,
    #[serde(default)]
    pub is_local: bool,
    #[serde(default)]
    pub health: ProviderHealth,
    #[serde(default)]
    pub detail: String,
}

#[vmux_api::contract(Default, Eq)]
pub struct ModelOptionEntry {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
}

#[vmux_api::contract(Eq)]
pub struct AcpModeOption {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
}

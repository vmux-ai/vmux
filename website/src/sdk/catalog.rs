use crate::Route;
use crate::i18n::{Locale, t};
use crate::sidebar::{SidebarRouteGroup, SidebarRouteItem, SidebarRouteSubgroup};

include!(concat!(env!("OUT_DIR"), "/sdk_catalog_generated.rs"));

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SdkCategory {
    CoreEcs,
    StorageSecurity,
    AppPlatform,
    EditorTerminal,
    AiRuntime,
    DxTesting,
}

impl SdkCategory {
    pub const ALL: &'static [Self] = &[
        Self::CoreEcs,
        Self::StorageSecurity,
        Self::AppPlatform,
        Self::EditorTerminal,
        Self::AiRuntime,
        Self::DxTesting,
    ];

    pub const fn slug(self) -> &'static str {
        match self {
            Self::CoreEcs => "core-ecs",
            Self::StorageSecurity => "storage-security",
            Self::AppPlatform => "app-platform",
            Self::EditorTerminal => "editor-terminal",
            Self::AiRuntime => "ai-runtime",
            Self::DxTesting => "dx-testing",
        }
    }

    pub const fn i18n_key(self) -> &'static str {
        match self {
            Self::CoreEcs => "sdk-crates-cat-core",
            Self::StorageSecurity => "sdk-crates-cat-storage",
            Self::AppPlatform => "sdk-crates-cat-platform",
            Self::EditorTerminal => "sdk-crates-cat-editor",
            Self::AiRuntime => "sdk-crates-cat-ai",
            Self::DxTesting => "sdk-crates-cat-dx",
        }
    }

    pub fn count(self) -> usize {
        SDK_CRATES.iter().filter(|c| c.category == self).count()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SdkCapabilityFilter {
    #[default]
    All,
    Headless,
    Ui,
    Tui,
    Wasm,
    DualLicensed,
}

impl SdkCapabilityFilter {
    pub const ALL: &'static [Self] = &[
        Self::All,
        Self::Headless,
        Self::Ui,
        Self::Tui,
        Self::Wasm,
        Self::DualLicensed,
    ];

    pub const fn i18n_key(self) -> &'static str {
        match self {
            Self::All => "sdk-crates-cap-all",
            Self::Headless => "sdk-crates-cap-headless",
            Self::Ui => "sdk-crates-cap-ui",
            Self::Tui => "sdk-crates-cap-tui",
            Self::Wasm => "sdk-crates-cap-wasm",
            Self::DualLicensed => "sdk-crates-cap-dual-license",
        }
    }

    pub fn matches(self, entry: &SdkCrateEntry) -> bool {
        match self {
            Self::All => true,
            Self::Headless => entry.headless,
            Self::Ui => entry.has_ui,
            Self::Tui => entry.has_tui,
            Self::Wasm => entry.wasm,
            Self::DualLicensed => entry.license == "MIT OR Apache-2.0",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SdkFeatureEntry {
    pub name: &'static str,
    pub enables: &'static [&'static str],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SdkCrateEntry {
    pub name: &'static str,
    pub dir: &'static str,
    pub description: &'static str,
    pub license: &'static str,
    pub category: SdkCategory,
    pub in_sdk_closure: bool,
    pub sdk_depth: usize,
    pub headless: bool,
    pub has_ui: bool,
    pub has_tui: bool,
    pub wasm: bool,
    pub sdk_feature: Option<&'static str>,
    pub ui_preview_href: Option<&'static str>,
    pub readme: Option<&'static str>,
    pub features: &'static [SdkFeatureEntry],
    pub depends_on: &'static [&'static str],
    pub used_by: &'static [&'static str],
    pub plugins: &'static [&'static str],
    pub components: &'static [&'static str],
    pub resources: &'static [&'static str],
    pub messages: &'static [&'static str],
    pub events: &'static [&'static str],
    pub ui_states: &'static [&'static str],
    pub example: Option<(&'static str, &'static str)>,
}

pub fn all_crates() -> &'static [SdkCrateEntry] {
    SDK_CRATES
}

pub fn find_crate(slug: &str) -> Option<&'static SdkCrateEntry> {
    SDK_CRATES.iter().find(|entry| entry.name == slug)
}

pub fn matches_query(entry: &SdkCrateEntry, raw_query: &str) -> bool {
    let query = raw_query.trim().to_ascii_lowercase();
    if query.is_empty() {
        return true;
    }
    if entry.name.to_ascii_lowercase().contains(&query)
        || entry.description.to_ascii_lowercase().contains(&query)
    {
        return true;
    }
    if entry
        .features
        .iter()
        .any(|f| f.name.to_ascii_lowercase().contains(&query))
    {
        return true;
    }
    entry
        .plugins
        .iter()
        .chain(entry.components.iter())
        .chain(entry.resources.iter())
        .chain(entry.messages.iter())
        .chain(entry.events.iter())
        .chain(entry.ui_states.iter())
        .any(|sym| sym.to_ascii_lowercase().contains(&query))
}

pub fn filter_crates(
    query: &str,
    category: Option<SdkCategory>,
    capability: SdkCapabilityFilter,
) -> Vec<&'static SdkCrateEntry> {
    SDK_CRATES
        .iter()
        .filter(|entry| category.is_none_or(|cat| entry.category == cat))
        .filter(|entry| capability.matches(entry))
        .filter(|entry| matches_query(entry, query))
        .collect()
}

pub fn crates_sidebar_group(
    locale: Locale,
    active_crate: Option<&str>,
    on_crates_index: bool,
    group_open: bool,
) -> SidebarRouteGroup {
    let active_category = active_crate.and_then(find_crate).map(|c| c.category);
    let subgroups = SdkCategory::ALL
        .iter()
        .map(|&cat| {
            let mut items: Vec<&SdkCrateEntry> =
                SDK_CRATES.iter().filter(|c| c.category == cat).collect();
            items.sort_by_key(|c| c.name);
            SidebarRouteSubgroup {
                label: t(cat.i18n_key()).to_string(),
                default_open: active_category == Some(cat)
                    || (on_crates_index && cat == SdkCategory::CoreEcs),
                items: items
                    .into_iter()
                    .map(|entry| SidebarRouteItem {
                        label: entry.name.to_string(),
                        route: Route::sdk_crate_detail(locale, entry.name),
                        active: active_crate == Some(entry.name),
                        badge: None,
                    })
                    .collect(),
            }
        })
        .collect();

    SidebarRouteGroup {
        label: t("sdk-crates-nav-group").to_string(),
        overview: Some(SidebarRouteItem {
            label: t("sdk-crates-nav-all").to_string(),
            route: Route::sdk_crates(locale),
            active: on_crates_index,
            badge: Some(SDK_CRATES.len().to_string()),
        }),
        default_open: group_open,
        subgroups,
    }
}

pub fn sdk_guide_sidebar_group(locale: Locale) -> SidebarRouteGroup {
    SidebarRouteGroup {
        label: t("nav-framework").to_string(),
        overview: Some(SidebarRouteItem {
            label: format!("← {}", t("sdk-crates-nav-guide")),
            route: Route::sdk(locale),
            active: false,
            badge: None,
        }),
        default_open: true,
        subgroups: Vec::new(),
    }
}
